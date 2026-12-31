//! Template tables (spec/ast.md §8, spec/sema-templates.md §4.1, §11.1).
//!
//! WP-069 lands the parse-time subset: template parameter lists, the
//! template decls' [`TemplateInfo`], template parameter records, the cold
//! default-argument and trailing-requires maps, requires-expression
//! requirements, and the [`AstBuilder`] constructors for template decls and
//! the dependent expression nodes of sema-templates.md §2.4. WP-070a adds
//! the specialization tables (`specs`, `member_specs`, `specializations`,
//! `instantiated_from`, `member_map`; sema-templates.md §4.1) and their
//! constructors ([`AstBuilder::class_spec`], [`AstBuilder::member_of_spec`]).
//! WP-070b adds the partial specialization tables (`partials` with their
//! [`ArgShape`] prefilters, sema-templates.md §4.4) and
//! [`AstBuilder::class_partial_spec`].

use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;

use crate::ast::Ast;
use crate::builder::{AstBuilder, DeclHead};
use crate::decl::{
    DeclFlags, DeclKind, FriendKind, Members, NewDecl, Payload, ScopeData, TemplLink, TemplLinkKind,
};
use crate::expr::{BinaryOp, ExprDeps, ExprFlags, ExprKind, ObjectKind, UnaryOp, ValueCategory};
use crate::ids::{
    ArgListId, ConstValueId, DeclId, ExprId, ListId, NnsId, QualType, RawId, TemplateParamListId,
};
use crate::mem::{HeapSize, MemReport, MemRow};
use crate::names::DeclName;
use crate::slot::ColdMap;
use crate::types::{ArgView, TemplateArg, TypeFlags, TypeKind};

/// A template parameter list ([temp.pre]/1): `template < params >
/// requires-clause?`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct TemplateParamList {
    /// The `template` keyword.
    pub template_loc: Loc,
    /// `<`.
    pub l_angle: Loc,
    /// `>`.
    pub r_angle: Loc,
    /// The nesting depth of the parameters ([temp.param]); `template<>`
    /// does not count (spec/sema-templates.md §2.1).
    pub depth: u16,
    /// The parameter decls (`TemplateTypeParm`, `NonTypeTemplateParm`,
    /// `TemplateTemplateParm`), as a `ListId` of `DeclId`s.
    pub params: ListId,
    /// The requires-clause after the head ([temp.pre]/9).
    pub requires: Option<ExprId>,
}

/// What a template decl (`ClassTemplate`, `FunctionTemplate`,
/// `VarTemplate`, `TypeAliasTemplate`, `Concept`) templates. Indexed by
/// the template decl's inline payload and its pattern's
/// [`TemplLink::Pattern`] index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct TemplateInfo {
    /// The template decl itself.
    pub decl: DeclId,
    /// Its parameters.
    pub params: TemplateParamListId,
    /// The templated declaration (none for a concept).
    pub pattern: Option<DeclId>,
    /// A concept's constraint-expression ([temp.concept]/1).
    pub constraint: Option<ExprId>,
}

/// A template parameter's position and form ([temp.param]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct TemplateParmInfo {
    /// The depth (number of enclosing non-empty template parameter lists).
    pub depth: u16,
    /// The position in its list.
    pub index: u16,
    /// A template parameter pack ([temp.variadic]/1).
    pub pack: bool,
    /// Declared with `typename` rather than `class` (type and template
    /// template parameters).
    pub typename_kw: bool,
    /// A type parameter's immediately-declared constraint ([temp.param]/4),
    /// a `ConceptSpecializationExpr`.
    pub constraint: Option<ExprId>,
    /// A template template parameter's own parameters.
    pub params: Option<TemplateParamListId>,
    /// A template template parameter's kind ([temp.param]/1, P2841R7).
    pub ttp_kind: TtpKind,
}

/// The kind of a template template parameter ([temp.param]/1): a
/// type-tt-parameter (`class`/`typename`), a variable-tt-parameter
/// (`auto`) or a concept-tt-parameter (`concept`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum TtpKind {
    /// `template <...> class P` ([temp.param]/1 type-tt-parameter).
    #[default]
    Type,
    /// `template <...> auto P` (variable-tt-parameter).
    Variable,
    /// `template <...> concept P` (concept-tt-parameter).
    Concept,
}

/// A requirement of a requires-expression ([expr.prim.req]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub enum Requirement {
    /// `expr ;` ([expr.prim.req.simple]).
    Simple(ExprId),
    /// `typename T::type ;` ([expr.prim.req.type]) and where the type
    /// begins (the failure note points there).
    Type(QualType, Loc),
    /// `{ expr } noexcept? -> type-constraint? ;`
    /// ([expr.prim.req.compound]); `constraint` is the immediately-declared
    /// constraint of the return-type-requirement.
    Compound {
        /// The expression.
        expr: ExprId,
        /// `noexcept` was written, here.
        noexcept: Option<Loc>,
        /// The return-type-requirement's constraint.
        constraint: Option<ExprId>,
    },
    /// `requires constraint-expression ;` ([expr.prim.req.nested]).
    Nested(ExprId),
}

/// A requires-expression's body and requirements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct RequiresData {
    /// The `RequiresExprBody` decl holding the parameters.
    pub body: DeclId,
    /// The parameters (`ParmVar` decls).
    pub params: ListId,
    first: u32,
    len: u32,
}

/// How a specialization came to be (spec/ast.md §8.2, clang's
/// `TemplateSpecializationKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
#[repr(u8)]
pub enum SpecKind {
    /// Named (`X<int>`) but neither instantiated nor explicitly
    /// specialized yet.
    Undeclared,
    /// Implicitly instantiated ([temp.inst]).
    ImplicitInstantiation,
    /// `template<> struct X<int> {...}` ([temp.expl.spec]).
    ExplicitSpecialization,
    /// `extern template struct X<int>;` ([temp.explicit]).
    ExplicitInstantiationDeclaration,
    /// `template struct X<int>;` ([temp.explicit]).
    ExplicitInstantiationDefinition,
}

/// A class, function or variable template specialization (24 bytes,
/// spec/ast.md §8.2). Indexed by the specialization's
/// [`TemplLink::Specialization`] payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct SpecInfo {
    /// The primary template (its first declaration).
    pub template: DeclId,
    /// The converted arguments, as written (sugared); the canonical list
    /// is `types.canonical_args(args)`.
    pub args: ArgListId,
    /// How the specialization came to be.
    pub kind: SpecKind,
    /// The pattern its definition was instantiated from (the primary
    /// template's pattern definition or a partial specialization); the
    /// template decl until instantiated.
    pub from: DeclId,
    /// The deduced arguments of the partial specialization `from`.
    pub from_args: Option<ArgListId>,
    /// Where the definition was first required ([temp.point]).
    pub point_of_instantiation: Loc,
    /// The arguments names print with: the canonical `args` (for a
    /// class specialization formed from a template-id) without the trailing
    /// arguments that equal their parameter's default (clang's
    /// `SuppressDefaultTemplateArgs`).
    pub print_args: ArgListId,
    /// Bit `i` set: argument `i` was taken from its parameter's default or
    /// equals it (clang's `TemplateArgument::getIsDefaulted`; debug
    /// information's `defaulted:`). Arguments past the 64th never are.
    pub defaulted: u64,
}

/// A member of a class template specialization (12 bytes, clang's
/// `MemberSpecializationInfo`). Indexed by the member's
/// [`TemplLink::MemberOfSpecialization`] payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct MemberSpecInfo {
    /// The member of the pattern it was instantiated from.
    pub instantiated_from: DeclId,
    /// How the member came to be.
    pub kind: SpecKind,
    /// Where its definition was first required.
    pub point_of_instantiation: Loc,
}

/// The prefilter shape of one argument of a partial specialization
/// (sema-templates.md §4.4), computed when the partial is declared: a
/// candidate whose argument does not fit is skipped without deduction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub enum ArgShape {
    /// Any argument (a dependent one, or one at or after a pack
    /// expansion).
    Any,
    /// A type whose canonical top level is `kind` with at least the
    /// qualifier bits `quals` (`T *`, `const T`, `T &`).
    Type {
        /// The canonical type class (`None`: any).
        kind: Option<TypeKind>,
        /// cv-qualifier bits the argument must carry.
        quals: u8,
    },
    /// Exactly this canonical argument (a non-dependent one).
    Exact(TemplateArg),
}

impl ArgShape {
    /// The shape of canonical partial-specialization argument `a`.
    fn of(types: &crate::types::TypeContext, a: TemplateArg) -> ArgShape {
        if !types.arg_flags(a).intersects(TypeFlags::DEPENDENT_INSTANTIATION) {
            return ArgShape::Exact(a);
        }
        let ArgView::Type(q) = a.view() else { return ArgShape::Any };
        let quals = q.quals_bits();
        let kind = match types.kind(q.ty()) {
            k @ (TypeKind::Pointer
            | TypeKind::LValueRef
            | TypeKind::RValueRef
            | TypeKind::MemberPointer
            | TypeKind::Function) => Some(k),
            TypeKind::CanonTemplateTypeParm if quals != 0 => None,
            _ => return ArgShape::Any,
        };
        ArgShape::Type { kind, quals }
    }

    /// Whether canonical argument `a` fits this shape.
    pub fn admits(self, types: &crate::types::TypeContext, a: TemplateArg) -> bool {
        match self {
            ArgShape::Any => true,
            ArgShape::Exact(x) => x == a,
            ArgShape::Type { kind, quals } => {
                let ArgView::Type(q) = a.view() else { return false };
                // An array carries its element's qualifiers
                // ([basic.type.qualifier]/3): `S<const F>` admits `const int[10]`.
                let qb = if q.quals_bits() & quals == quals {
                    q.quals_bits()
                } else {
                    types.effective_quals(q).bits()
                };
                qb & quals == quals && kind.is_none_or(|k| types.kind(q.ty()) == k)
            }
        }
    }
}

/// A class or variable template partial specialization ([temp.spec.partial],
/// sema-templates.md §4.1): a `CXXRecord` or `Var` with a
/// [`TemplLinkKind::PartialSpecialization`] link to this record. Each
/// redeclaration has its own `PartialSpecInfo` holding that declaration's
/// template parameter list and converted arguments (as clang's per-decl
/// `getTemplateParameters()`, WP-3740); [`TemplateTables::partials_of`]
/// holds the most recent declaration's row. It has no template decl of its
/// own (as clang: `getDescribedClassTemplate` is null), so
/// [`Ast::described_template`] is `None` for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct PartialSpecInfo {
    /// This partial specialization declaration.
    pub partial: DeclId,
    /// The primary template (its first decl).
    pub template: DeclId,
    /// The partial's template parameter list.
    pub params: TemplateParamListId,
    /// The converted arguments, sugared (`X<T *>`; a non-type argument
    /// is its value, `1` for `f(1)`): what matching and ordering read.
    /// The arguments as written are [`TemplateTables::args_as_written`]
    /// of [`Self::partial`] (WP-3016).
    pub args: ArgListId,
    /// `types.canonical_args(args)`.
    pub canonical: ArgListId,
    /// Whether any parameter of the partial is a pack (matching such a
    /// partial is WP-072).
    pub has_pack: bool,
    shapes: u32,
    shapes_len: u32,
}

/// The ctor-initializer of a constructor definition in a template (the
/// pattern), as written: [`TemplateTables::pattern_mem_inits`],
/// spec/ast.md §8.6 (WP-3026). Its instantiations substitute into it;
/// a constructor that is no pattern has its resolved list instead
/// ([`Ast::ctor_inits`]).
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct PatternMemInits {
    /// The `:` that begins the ctor-initializer; `None` when the
    /// definition has no ctor-initializer (`S() {}`: the record is then
    /// the empty list, and says so).
    pub colon: Option<Loc>,
    /// A mem-initializer failed its definition-time check (diagnosed):
    /// the instantiations add no implicit initializers. An identifier the
    /// definition could not resolve stays in `inits`
    /// ([`PatternMemInitId::Ident`]); one whose packs are ill-formed
    /// ([temp.variadic]/12) is left out.
    pub failed: bool,
    /// The mem-initializers in written order.
    pub inits: Box<[PatternMemInit]>,
}

/// One mem-initializer of a [`PatternMemInits`] ([class.base.init]/1).
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct PatternMemInit {
    /// The mem-initializer-id as the definition resolved it.
    pub id: PatternMemInitId,
    /// The written range: `loc` is the first token (the qualifier's, if
    /// any; clang's `getSourceRange` begin), `end` the last (`)`, `}`, or
    /// the `...` of a pack expansion).
    pub loc: Loc,
    /// See `loc`.
    pub end: Loc,
    /// `B(args)...` ([temp.variadic]/5.4).
    pub pack_expansion: bool,
    /// The initializer.
    pub init: PatternMemInitArgs,
}

/// What a pattern mem-initializer-id names at the definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub enum PatternMemInitId {
    /// A non-static data member of the class: a `Field`, or the
    /// `IndirectField` of a member of an anonymous union or struct. It
    /// was written as an identifier, the member's name, which each
    /// instantiation looks up again in the instantiated class.
    Member(DeclId),
    /// A class type: a base (dependent ones included, `B<T>`) or the
    /// class itself (a delegating constructor, `S` or `S<T>`), as
    /// written (sugar kept). `ident` is the identifier when it was
    /// written as one that each instantiation looks up again
    /// ([class.base.init]/2); `None` when the type is bound at the
    /// definition (a qualified name, a template-id, `decltype`, a
    /// splice, a template parameter, or a typedef found outside a class
    /// with dependent bases).
    Type {
        /// The type.
        ty: QualType,
        /// The written identifier, when looked up again.
        ident: Option<Symbol>,
    },
    /// An identifier the definition could not resolve (it names no member
    /// of the class and no type, [class.base.init]/2): diagnosed there,
    /// the record is `failed`, and the instantiations skip it.
    Ident(Symbol),
}

/// The initializer of a [`PatternMemInit`].
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub enum PatternMemInitArgs {
    /// `( expression-list )`, possibly empty. A braced-init-list argument
    /// is a type-`void` `InitListExpr` (as in a dependent call).
    Paren {
        /// The arguments (a pack expansion is one `PackExpansionExpr`).
        args: Box<[ExprId]>,
        /// The `(`.
        lparen: Loc,
        /// The `)`.
        rparen: Loc,
    },
    /// A braced-init-list: a type-`void` `InitListExpr` (§5.6) whose
    /// `{`/`}` are its location and end location; a designated clause is
    /// a `DesignatedInitExpr`, a nested list another such `InitListExpr`.
    List(ExprId),
}

/// A completeness assertion left uninstantiated at the end of the unit.
/// An emitted reference would invalidate that decision.
#[derive(Debug, kiln_snap::Snap)]
pub struct SkippedCheck {
    /// Location of the sizeof expression in the pattern.
    pub at: Loc,
    /// Type argument as printed in the diagnostic.
    pub ty: String,
    /// The first request for this check.
    pub request: Loc,
    /// First declarations of the functions that must remain unused.
    pub referrers: Vec<DeclId>,
}

/// Template tables (spec/ast.md §8, M3).
#[derive(Debug, kiln_snap::Snap)]
pub struct TemplateTables {
    param_lists: Vec<TemplateParamList>,
    infos: Vec<TemplateInfo>,
    parms: Vec<TemplateParmInfo>,
    requirements: Vec<Requirement>,
    requires: Vec<RequiresData>,
    /// Default template arguments, by parameter decl (the cold "template
    /// default args" map, spec/ast.md §8.1).
    pub defaults: ColdMap<DeclId, TemplateArg>,
    /// A parameter of a template redeclaration without a default of its
    /// own whose earlier declaration has one ([temp.param]/12): the
    /// parameter that owns the default it inherits (clang
    /// `DefaultArgStorage::getInheritedFrom`, `-ast-dump`'s `inherited
    /// from`).
    pub inherited_defaults: ColdMap<DeclId, DeclId>,
    /// Trailing requires-clauses of function declarations
    /// ([dcl.decl.general]/2).
    pub trailing_requires: ColdMap<DeclId, ExprId>,
    /// The ctor-initializer of each constructor definition in a template
    /// (the pattern), as written (§8.6, WP-3026): write-once at the
    /// definition (or by the module-image importer); read by
    /// [`Ast::pattern_mem_inits`] and by each instantiation.
    pub pattern_mem_inits: ColdMap<DeclId, PatternMemInits>,
    /// Explicit template arguments of dependent and unresolved names. For
    /// a concept-id with a converted injected-class-name, the arguments
    /// as written for mangling (WP-4405).
    pub expr_targs: ColdMap<ExprId, ArgListId>,
    /// Nested-name-specifiers of dependent and unresolved names. A
    /// destructor member rebuilt from a repeated qualifier (`T::~T`) also
    /// keeps its resolved qualifier here, with its location in `expr_begin`.
    pub expr_nns: ColdMap<ExprId, NnsId>,
    /// The definition-context lookup sets of dependent operator
    /// expressions ([temp.dep.candidate]/1; §8.5, WP-2021).
    pub oper_lookups: crate::oper_lookup::OperLookups,
    /// The first token of a qualified dependent name whose qualifier is
    /// not its own location (clang's `getBeginLoc`).
    pub expr_begin: ColdMap<ExprId, Loc>,
    /// The parameter pack of a `sizeof...` whose substitution gave this
    /// integer literal: clang keeps a non-dependent `SizeOfPackExpr`,
    /// which still mangles as `sZ <template-param>` (spec/abi.md §8.15).
    pub size_of_pack_origin: ColdMap<ExprId, DeclId>,
    /// The partial arguments of a `sizeof...` whose pack was bound to
    /// elements some of which are pack expansions (`{int, Ts...}`), on
    /// the expression substitution formed for it: clang keeps a partially
    /// substituted `SizeOfPackExpr`, which mangles as `sP
    /// <template-arg>* E` (spec/abi.md §8.15).
    pub size_of_pack_partial: ColdMap<ExprId, ArgListId>,
    /// The selected element a substituted `pack...[i]` became, mapped to
    /// that pack-index expression of the pattern: clang keeps a
    /// non-dependent `PackIndexingExpr`, which still mangles as nothing
    /// (spec/abi.md §8.15, WP-1060).
    pub pack_index_origin: ColdMap<ExprId, ExprId>,
    /// The selected element a substituted `pack...[i]` became, mapped to
    /// its substituted index: the written form clang's non-dependent
    /// `PackIndexingExpr` keeps (spec/sema-templates.md §7.4, WP-3582).
    pub pack_index_written: ColdMap<ExprId, ExprId>,
    /// The `.`/`->` of a dependent member access (diagnostics after
    /// substitution point at the operator, as clang's `OperatorLoc`).
    pub member_op_loc: ColdMap<ExprId, Loc>,
    /// A `CXXPseudoDestructorExpr` on a dependent object whose
    /// destructor name `~N` named no type at the definition: the
    /// identifier `N`, looked up in the object's class at instantiation
    /// (clang's identifier-only `PseudoDestructorTypeStorage`; WP-457).
    pub pseudo_dtor_name: ColdMap<ExprId, Symbol>,
    /// A `CXXPseudoDestructorExpr` `p->S::F::~Q()` with a dependent `S`:
    /// the first type-name `S::F` and where `F` is, checked against the
    /// object's type at instantiation (clang's `ScopeType`; WP-1155).
    /// Also the qualifier of a dependent `T::~T` or `X<T>::~X`, including
    /// the substituted type if the result remains a pseudo-destructor.
    pub pseudo_dtor_first: ColdMap<ExprId, (QualType, Loc)>,
    /// The `template` keyword after the qualifier of a qualified name
    /// (`N::template v<T>`; clang's `TemplateKWLoc`), which the printer
    /// writes back (WP-308).
    pub template_kw: ColdMap<ExprId, Loc>,
    /// What lookup found for each declaration of an
    /// `UnresolvedLookupExpr` (spec/ast.md §8.8, WP-3400): a list
    /// parallel to the node's declarations holding the `UsingShadow`
    /// through which an element was found, else the element itself;
    /// present only when at least one element was found through a
    /// using-shadow. Read with [`Ast::unresolved_shadow`] and
    /// [`Ast::unresolved_found_pairs`].
    pub unresolved_found: ColdMap<ExprId, ListId>,
    /// The enclosing class (`CXXRecord`) whose `UnresolvedUsingValue` an
    /// unqualified implicit `CXXDependentScopeMemberExpr` (`base == None`,
    /// `expr_nns == None`) found at template definition time
    /// ([temp.dep.general]/4, WP-4773): instantiation looks the name up in
    /// that class's specialization rather than starting from the current
    /// context, so a nested template's newly-concrete dependent base cannot
    /// shadow the enclosing class's `using`-declaration.
    pub dependent_using_owner: ColdMap<ExprId, DeclId>,
    /// Definition-time found declarations (`found.found`: the `UsingShadow`
    /// when found through a using-declaration, else the declaration itself,
    /// including `UnresolvedUsingValue` declarations and the class's own
    /// members) for a `CXXDependentScopeMemberExpr` whose definition-time
    /// lookup found declarations in the current instantiation or an enclosing
    /// class template ([basic.scope.class]/2, [class.mem.general]/7,
    /// [temp.dep.expr], spec/ast.md §8.10; WP-4869).
    /// Read with [`Ast::dependent_member_found`].
    pub dependent_member_found: ColdMap<ExprId, ListId>,
    /// The templated declaration (pattern) whose template-head declares
    /// a concept template parameter: its semantic parent for mangling a
    /// type-constraint that names it (clang 22's `N <owner> <name> E`,
    /// spec/abi.md; P2841R7).
    pub ttp_owner: ColdMap<DeclId, DeclId>,
    /// A friend function template whose constraints name a parameter of
    /// an enclosing template ([temp.friend]/9; clang
    /// `FriendConstraintRefersToEnclosingTemplate`), declared by a class
    /// template specialization: that class, its mangling scope (clang 22's
    /// `N <class> F <name>`, spec/abi.md §"Member-like constrained
    /// friends"; WP-1146).
    pub member_like_friend: ColdMap<DeclId, DeclId>,
    /// Unnamed local classes (canonical first `DeclId`s in a `ListId`) whose
    /// typedef/alias linkage name is suppressed while mangling eligible
    /// symbols of an instantiated function or variable (WP-4263).
    pub anon_window_tags: ColdMap<DeclId, ListId>,
    /// Set by sema right before it creates a template's pattern: the next
    /// declaration the builder adds is neither a member nor a name (its
    /// template decl is both, [`AstBuilder::template_decl`]).
    pub pattern_next: bool,
    /// The number of enclosing template parameter scopes; while non-zero
    /// new declarations get `DEPENDENT_CTX` ([temp.dep]).
    pub dependent_depth: u32,
    specs: Vec<SpecInfo>,
    member_specs: Vec<MemberSpecInfo>,
    /// Explicit instantiations targeting a declaration (keyed by its canonical
    /// first `DeclId`), in source order: `(directive_loc, qualifier)` where
    /// `directive_loc` is the `extern` or `template` keyword and `None` means
    /// unqualified (spec/ast.md §4.2, WP-3721).
    explicit_inst_qualifiers: FxHashMap<DeclId, Vec<(Loc, Option<NnsId>)>>,
    /// Explicit instantiation declarator types that carry written expressions
    /// (such as `noexcept(expr)` or parameter/return expressions on
    /// `template void g<int>(int) noexcept(noexcept(f(1L)));`), keyed by the
    /// canonical first `DeclId`, in source order: `(directive_loc, ty)`
    /// (spec/ast.md §8.3, WP-3784). Populated only when
    /// `types.has_written_exprs(ty)` holds.
    explicit_inst_types: FxHashMap<DeclId, Vec<(Loc, QualType)>>,
    /// Members of class specializations explicitly instantiated by a
    /// definition (`template void X<int>::f();`), keyed by the
    /// declaration they follow in their lexical context (the context
    /// itself only for the translation unit with no member yet; in an
    /// empty namespace, linkage specification or export block, the
    /// declaration before the block, since the block as a key means
    /// "after it", WP-1425): codegen defines them at that point, once, as
    /// clang's `HandleTopLevelDecl` does.
    explicit_member_insts: FxHashMap<DeclId, Vec<DeclId>>,
    /// The definitions instantiated by the end-of-translation-unit drain
    /// ([temp.point]/7), in instantiation order: codegen hands them to
    /// `EmitGlobal` after the translation unit's own declarations, as
    /// clang's `PerformPendingInstantiations` → `HandleTopLevelDecl`
    /// (spec/codegen.md §2a).
    end_of_tu_defs: Vec<DeclId>,
    /// First declarations of checks omitted at the end of the unit.
    skipped_checks: FxHashMap<DeclId, SkippedCheck>,
    /// Derived from the final decisions. Rebuild on a restored AST too.
    #[snap(skip)]
    skipped_by_referrer: std::sync::OnceLock<FxHashMap<DeclId, DeclId>>,
    /// The variable definitions instantiated at a reference while the
    /// translation unit is parsed ([temp.point]/1, [temp.inst]/7; clang
    /// `DoMarkVarDeclReferenced` instantiates a variable usable in
    /// constant expressions at once, and `InstantiateVariableDefinition`
    /// hands it to `HandleCXXStaticMemberVarInstantiation` there), in
    /// order, as `(anchor, after, variable)`: codegen hands the variable
    /// to `EmitGlobal` right before namespace member `anchor` (the
    /// declaration containing the reference), or right after it when
    /// `after` (the reference is in a declaration that is no member, such
    /// as a `static_assert`; `anchor` is then the last member before it,
    /// or the namespace itself when it had none). spec/codegen.md §2a.
    /// Since WP-1825 also the imported inline `used` functions the
    /// translation unit names (first declarations), which clang hands to
    /// codegen as it loads them (spec/modules.md §7).
    ref_var_insts: Vec<(DeclId, bool, DeclId)>,
    /// Classes in `explicit_member_insts` whose members codegen defines
    /// only there, not where the class was first declared in its lexical
    /// context: an explicit instantiation definition following an
    /// explicit instantiation declaration (`extern template struct
    /// X<int>; ... template struct X<int>;`).
    moved_class_insts: FxHashSet<DeclId>,
    /// The number of template arguments written (or deduced) where a
    /// class template specialization was first formed, before defaults
    /// filled the rest: GCC's `NON_DEFAULT_TEMPLATE_ARGS_COUNT`, which
    /// GCC-style names (`display_string_of`) print up to, explicitly
    /// written defaults included (spec/reflection.md §3.9).
    written_args: FxHashMap<DeclId, u32>,
    /// The template arguments written on an explicit specialization or
    /// explicit instantiation of a class template, on a partial
    /// specialization of a class or variable template, and on each
    /// declaration of an explicit specialization of a function or
    /// variable template that writes them, as written (sugar and
    /// trailing defaults kept; a non-type argument the expression written,
    /// `ArgView::Expr`, never its value; spec/ast.md §8.3, WP-3016,
    /// WP-3142): clang's `getTemplateArgsAsWritten`, which the type
    /// printer prints in place of the converted arguments of a class
    /// specialization (`TypePrinter::printTag`; spec/codegen.md
    /// "Sanitizers"; not of a partial specialization).
    args_as_written: FxHashMap<DeclId, ArgListId>,
    /// Per-declaration written template arguments `(name_loc, args)` in
    /// source order for explicit specializations and explicit
    /// instantiations that cannot be reconstructed solely from a single
    /// `args_as_written` + `DeclNode::loc` (entities declared more than
    /// once, and explicit instantiations of variable or function templates
    /// that write `<...>`), keyed by canonical first `DeclId` (spec/ast.md
    /// §8.3, WP-3766). Single-declaration class explicit specializations
    /// and instantiations, single-declaration variable explicit
    /// specializations, and pure redeclared function explicit
    /// specializations store nothing here.
    spec_written_args: FxHashMap<DeclId, Vec<(Loc, ArgListId)>>,
    /// Functions explicitly instantiated by a definition before their
    /// template's definition was seen, in order: instantiated at the end
    /// of the TU, where codegen defines them (clang
    /// `PerformPendingInstantiations` hands them to `HandleTopLevelDecl`),
    /// not at the explicit instantiation.
    late_explicit_insts: Vec<DeclId>,
    late_explicit_set: FxHashSet<DeclId>,
    /// Class template specializations (first decls) that carry their
    /// template's `preferred_name` attributes: instantiated from the
    /// primary, or named by a template-id while still undeclared after
    /// the attribute (clang `InstantiateClass` / `CheckTemplateIdType`
    /// `InstantiateAttrsForDecl`; spec/sema.md §5.22).
    preferred_named: FxHashSet<DeclId>,
    /// `(first decl of template, canonical args) -> specialization`
    /// (spec/ast.md §8.3).
    specializations: FxHashMap<(DeclId, ArgListId), DeclId>,
    /// Each template's specializations in creation order (dump order,
    /// ast-dump.md §5), by first decl of the template.
    spec_order: FxHashMap<DeclId, Vec<DeclId>>,
    /// The pattern of instantiated decls without a [`TemplLink`] (fields,
    /// enumerators, parameters, typedefs, locals; spec/ast.md §8.2).
    instantiated_from: FxHashMap<DeclId, DeclId>,
    /// `(specialization, pattern member) -> instantiated member`
    /// (`find_instantiated_decl`, sema-templates.md §5.3).
    member_map: FxHashMap<(DeclId, DeclId), DeclId>,
    /// Partial specializations (§4.4).
    partials: Vec<PartialSpecInfo>,
    /// The prefilter shapes of every partial, by `PartialSpecInfo` range.
    shapes: Vec<ArgShape>,
    /// Each template's partial specializations in declaration order, by
    /// first decl of the template.
    partials_of: FxHashMap<DeclId, Vec<u32>>,
    /// `(template, canonical args) -> partial` (redeclarations).
    partial_map: FxHashMap<(DeclId, ArgListId), u32>,
    /// Template parameter objects ([temp.param]/8, sema-templates.md
    /// §6.10): one `TemplateParamObject` per interned class-type value
    /// (the value's id determines its type).
    param_objects: FxHashMap<ConstValueId, DeclId>,
    /// The value of each template parameter object.
    param_object_values: FxHashMap<DeclId, ConstValueId>,
}

/// What the template tables hold for one expression, taken apart for a
/// reader that must not miss anything ([`TemplateTables::expr_parts`]).
pub(crate) struct ExprTemplateParts<'a> {
    pub args: Option<ArgListId>,
    pub qualifier: Option<NnsId>,
    pub operators: Option<&'a [crate::oper_lookup::OperCandidate]>,
    pub pack_of_size: Option<DeclId>,
    pub partial_pack: Option<ArgListId>,
    pub pack_element_of: Option<ExprId>,
    pub pack_index: Option<ExprId>,
    pub destroyed_name: Option<Symbol>,
    pub destroyed_scope: Option<QualType>,
    pub template_kw: bool,
    pub using_owner: Option<DeclId>,
    pub member_found: Option<ListId>,
}

impl ExprTemplateParts<'_> {
    /// Whether the tables hold nothing for the expression.
    pub(crate) fn is_empty(&self) -> bool {
        matches!(
            self,
            ExprTemplateParts {
                args: None,
                qualifier: None,
                operators: None,
                pack_of_size: None,
                partial_pack: None,
                pack_element_of: None,
                pack_index: None,
                destroyed_name: None,
                destroyed_scope: None,
                template_kw: false,
                using_owner: None,
                member_found: None,
            }
        )
    }
}

impl Default for TemplateTables {
    fn default() -> Self {
        let dummy_list = TemplateParamList {
            template_loc: Loc::INVALID,
            l_angle: Loc::INVALID,
            r_angle: Loc::INVALID,
            depth: 0,
            params: ListId::EMPTY,
            requires: None,
        };
        let dummy_parm = TemplateParmInfo {
            depth: 0,
            index: 0,
            pack: false,
            typename_kw: false,
            constraint: None,
            params: None,
            ttp_kind: TtpKind::Type,
        };
        Self {
            param_lists: vec![dummy_list],
            infos: Vec::new(),
            parms: vec![dummy_parm],
            requirements: Vec::new(),
            requires: Vec::new(),
            defaults: ColdMap::new("template_defaults"),
            inherited_defaults: ColdMap::new("template_inherited_defaults"),
            trailing_requires: ColdMap::new("trailing_requires"),
            pattern_mem_inits: ColdMap::new("pattern_mem_inits"),
            expr_targs: ColdMap::new("expr_targs"),
            expr_begin: ColdMap::new("expr_begin"),
            size_of_pack_origin: ColdMap::new("size_of_pack_origin"),
            size_of_pack_partial: ColdMap::new("size_of_pack_partial"),
            pack_index_origin: ColdMap::new("pack_index_origin"),
            pack_index_written: ColdMap::new("pack_index_written"),
            member_op_loc: ColdMap::new("member_op_loc"),
            pseudo_dtor_name: ColdMap::new("pseudo_dtor_name"),
            pseudo_dtor_first: ColdMap::new("pseudo_dtor_first"),
            template_kw: ColdMap::new("template_kw"),
            unresolved_found: ColdMap::new("unresolved_found"),
            dependent_using_owner: ColdMap::new("dependent_using_owner"),
            dependent_member_found: ColdMap::new("dependent_member_found"),
            ttp_owner: ColdMap::new("ttp_owner"),
            member_like_friend: ColdMap::new("member_like_friend"),
            anon_window_tags: ColdMap::new("anon_window_tags"),
            expr_nns: ColdMap::new("expr_nns"),
            oper_lookups: crate::oper_lookup::OperLookups::new(),
            pattern_next: false,
            dependent_depth: 0,
            specs: Vec::new(),
            member_specs: Vec::new(),
            explicit_inst_qualifiers: FxHashMap::default(),
            explicit_inst_types: FxHashMap::default(),
            explicit_member_insts: FxHashMap::default(),
            end_of_tu_defs: Vec::new(),
            skipped_checks: FxHashMap::default(),
            skipped_by_referrer: std::sync::OnceLock::new(),
            ref_var_insts: Vec::new(),
            moved_class_insts: FxHashSet::default(),
            written_args: FxHashMap::default(),
            args_as_written: FxHashMap::default(),
            spec_written_args: FxHashMap::default(),
            late_explicit_insts: Vec::new(),
            late_explicit_set: FxHashSet::default(),
            preferred_named: FxHashSet::default(),
            specializations: FxHashMap::default(),
            spec_order: FxHashMap::default(),
            instantiated_from: FxHashMap::default(),
            member_map: FxHashMap::default(),
            partials: Vec::new(),
            shapes: Vec::new(),
            partials_of: FxHashMap::default(),
            partial_map: FxHashMap::default(),
            param_objects: FxHashMap::default(),
            param_object_values: FxHashMap::default(),
        }
    }
}

impl TemplateTables {
    /// The largest template parameter list index (the snapshot range
    /// check).
    pub(crate) fn max_param_list(&self) -> usize {
        self.param_lists.len().saturating_sub(1)
    }

    /// All that is stored for expression `e` (spec/ast.md §18.14.13). Every
    /// table is named here, without `..`: a new one does not compile until
    /// it is passed on or named as one that holds nothing of an expression's
    /// meaning.
    pub(crate) fn expr_parts(&self, e: ExprId) -> ExprTemplateParts<'_> {
        let TemplateTables {
            expr_targs,
            expr_nns,
            oper_lookups,
            size_of_pack_origin,
            size_of_pack_partial,
            pack_index_origin,
            pack_index_written,
            pseudo_dtor_name,
            pseudo_dtor_first,
            template_kw,
            dependent_using_owner,
            dependent_member_found,
            // Parallel to an `UnresolvedLookupExpr`'s declarations:
            // [`Ast::unresolved_found_pairs`] has both.
            unresolved_found: _,
            // Source locations.
            expr_begin: _,
            member_op_loc: _,
            // The records of a `RequiresExpr`: by its `b` word.
            requirements: _,
            requires: _,
            // Keyed by a declaration or a template, or the parser's state.
            param_lists: _,
            infos: _,
            parms: _,
            defaults: _,
            inherited_defaults: _,
            trailing_requires: _,
            pattern_mem_inits: _,
            ttp_owner: _,
            member_like_friend: _,
            anon_window_tags: _,
            pattern_next: _,
            dependent_depth: _,
            specs: _,
            member_specs: _,
            explicit_inst_qualifiers: _,
            explicit_inst_types: _,
            explicit_member_insts: _,
            end_of_tu_defs: _,
            skipped_checks: _,
            skipped_by_referrer: _,
            ref_var_insts: _,
            moved_class_insts: _,
            written_args: _,
            args_as_written: _,
            spec_written_args: _,
            late_explicit_insts: _,
            late_explicit_set: _,
            preferred_named: _,
            specializations: _,
            spec_order: _,
            instantiated_from: _,
            member_map: _,
            partials: _,
            shapes: _,
            partials_of: _,
            partial_map: _,
            param_objects: _,
            param_object_values: _,
        } = self;
        ExprTemplateParts {
            args: expr_targs.get(e).copied(),
            qualifier: expr_nns.get(e).copied(),
            operators: oper_lookups.of(e),
            pack_of_size: size_of_pack_origin.get(e).copied(),
            partial_pack: size_of_pack_partial.get(e).copied(),
            pack_element_of: pack_index_origin.get(e).copied(),
            pack_index: pack_index_written.get(e).copied(),
            destroyed_name: pseudo_dtor_name.get(e).copied(),
            destroyed_scope: pseudo_dtor_first.get(e).map(|x| x.0),
            template_kw: template_kw.contains(e),
            using_owner: dependent_using_owner.get(e).copied(),
            member_found: dependent_member_found.get(e).copied(),
        }
    }

    /// Template parameter list `l`.
    pub fn param_list(&self, l: TemplateParamListId) -> &TemplateParamList {
        &self.param_lists[l.index() as usize]
    }

    /// The template parameter lists, in construction order.
    pub fn param_lists(&self) -> impl Iterator<Item = &TemplateParamList> {
        self.param_lists.iter().skip(1)
    }

    /// Template info `i` (a [`TemplLink::Pattern`] index or a template
    /// decl's payload).
    pub fn info(&self, i: u32) -> Option<&TemplateInfo> {
        self.infos.get(i as usize)
    }

    /// The requirements of requires-expression record `r`.
    pub fn requirements(&self, r: &RequiresData) -> &[Requirement] {
        &self.requirements[r.first as usize..(r.first + r.len) as usize]
    }

    /// Requires-expression record `i`.
    pub fn requires_data(&self, i: u32) -> Option<&RequiresData> {
        self.requires.get(i as usize)
    }

    /// The number of requires-expression records.
    pub fn requires_len(&self) -> u32 {
        self.requires.len() as u32
    }

    /// Specialization record `i` (a [`TemplLink::Specialization`] index).
    pub fn spec(&self, i: u32) -> Option<&SpecInfo> {
        self.specs.get(i as usize)
    }

    /// Updates specialization record `i` after instantiation (`kind`,
    /// `from`, `from_args`, point of instantiation). The template and
    /// arguments never change.
    /// Records that specialization `spec` (its first decl) carries its
    /// template's `preferred_name` attributes.
    pub fn mark_preferred_named(&mut self, spec: DeclId) {
        let _ = self.preferred_named.insert(spec);
    }

    /// Whether [`TemplateTables::mark_preferred_named`] recorded `spec`.
    pub fn is_preferred_named(&self, spec: DeclId) -> bool {
        self.preferred_named.contains(&spec)
    }

    pub fn update_spec(&mut self, i: u32, f: impl FnOnce(&mut SpecInfo)) {
        if let Some(s) = self.specs.get_mut(i as usize) {
            let (t, a) = (s.template, s.args);
            f(s);
            s.template = t;
            s.args = a;
        }
    }

    /// Member-of-specialization record `i`.
    pub fn member_spec(&self, i: u32) -> Option<&MemberSpecInfo> {
        self.member_specs.get(i as usize)
    }

    /// Updates member record `i` (`kind`, point of instantiation).
    pub fn update_member_spec(&mut self, i: u32, f: impl FnOnce(&mut MemberSpecInfo)) {
        if let Some(s) = self.member_specs.get_mut(i as usize) {
            let from = s.instantiated_from;
            f(s);
            s.instantiated_from = from;
        }
    }

    /// The specialization of `template` (its first decl) for the
    /// canonical argument list `canonical`.
    pub fn find_spec(&self, template: DeclId, canonical: ArgListId) -> Option<DeclId> {
        self.specializations.get(&(template, canonical)).copied()
    }

    /// Retires a failed specialization `spec` of `template` for
    /// `canonical` so it is no longer reachable from [`Self::find_spec`]
    /// or [`Self::specs_of`] (WP-3697).
    pub fn retire_spec(&mut self, template: DeclId, canonical: ArgListId, spec: DeclId) {
        if self.specializations.get(&(template, canonical)) == Some(&spec) {
            let _ = self.specializations.remove(&(template, canonical));
        }
        if let Some(order) = self.spec_order.get_mut(&template)
            && let Some(pos) = order.iter().rposition(|&d| d == spec)
        {
            order.remove(pos);
        }
    }

    /// The specializations of `template` (its first decl) in creation
    /// order.
    pub fn specs_of(&self, template: DeclId) -> &[DeclId] {
        self.spec_order.get(&template).map_or(&[], Vec::as_slice)
    }

    /// The number of specializations (of every template).
    pub fn spec_count(&self) -> usize {
        self.specs.len()
    }

    /// The member of specialization `spec` instantiated from the pattern
    /// member `pattern`.
    pub fn find_member(&self, spec: DeclId, pattern: DeclId) -> Option<DeclId> {
        self.member_map.get(&(spec, pattern)).copied()
    }

    /// Every instantiated member, as `(specialization, pattern member,
    /// instantiated member)`, in no particular order.
    pub fn member_insts(&self) -> impl Iterator<Item = (DeclId, DeclId, DeclId)> + '_ {
        self.member_map.iter().map(|(&(spec, pattern), &inst)| (spec, pattern, inst))
    }

    /// Records that `inst`, a member of specialization `spec`, was
    /// instantiated from the pattern member `pattern`.
    pub fn record_member(&mut self, spec: DeclId, pattern: DeclId, inst: DeclId) {
        let _ = self.member_map.insert((spec, pattern), inst);
    }

    /// Takes back [`TemplateTables::record_member`]: the instantiation of
    /// `pattern` in `spec` failed.
    pub fn forget_member(&mut self, spec: DeclId, pattern: DeclId) {
        let _ = self.member_map.remove(&(spec, pattern));
    }

    /// Records that `member` was explicitly instantiated by a definition
    /// right after `after` (see `explicit_member_insts`).
    pub fn add_explicit_member_inst(&mut self, after: DeclId, member: DeclId) {
        self.explicit_member_insts.entry(after).or_default().push(member);
    }

    /// Records that the explicit instantiation definition of class
    /// `class` appears right after `after`, later than the class's first
    /// declaration in its lexical context (see `moved_class_insts`).
    pub fn add_moved_class_inst(&mut self, after: DeclId, class: DeclId) {
        self.add_explicit_member_inst(after, class);
        let _ = self.moved_class_insts.insert(class);
    }

    /// Whether the members of class `class` are defined at a later
    /// explicit instantiation definition (see `moved_class_insts`).
    pub fn is_moved_class_inst(&self, class: DeclId) -> bool {
        self.moved_class_insts.contains(&class)
    }

    /// Records that function `d` (a first declaration) is explicitly
    /// instantiated by a definition before its template's definition
    /// (see `late_explicit_insts`).
    pub fn add_late_explicit_inst(&mut self, d: DeclId) {
        if self.late_explicit_set.insert(d) {
            self.late_explicit_insts.push(d);
        }
    }

    /// The late explicit instantiations (see `late_explicit_insts`), in
    /// order.
    pub fn late_explicit_insts(&self) -> &[DeclId] {
        &self.late_explicit_insts
    }

    /// Whether `d` (a first declaration) is a late explicit
    /// instantiation (see `late_explicit_insts`).
    pub fn is_late_explicit_inst(&self, d: DeclId) -> bool {
        self.late_explicit_set.contains(&d)
    }

    /// Records that class template specialization `spec` was formed from
    /// `n` written arguments ([`Self::written_args`]); the first record
    /// stays.
    pub fn set_written_args(&mut self, spec: DeclId, n: u32) {
        self.written_args.entry(spec).or_insert(n);
    }

    /// The number of arguments written where class template
    /// specialization `spec` was first formed, if recorded.
    pub fn written_args(&self, spec: DeclId) -> Option<u32> {
        self.written_args.get(&spec).copied()
    }

    /// Records the template arguments written on an explicit
    /// specialization or instantiation `spec`
    /// ([`Self::args_as_written`]); with `replace`, over a previous
    /// record.
    pub fn set_args_as_written(&mut self, spec: DeclId, args: ArgListId, replace: bool) {
        if replace {
            self.args_as_written.insert(spec, args);
        } else {
            self.args_as_written.entry(spec).or_insert(args);
        }
    }

    /// The template arguments written on explicit specialization or
    /// instantiation `spec`, partial specialization `spec`, or declaration
    /// `spec` of a function or variable template's explicit
    /// specialization ([`Self::args_as_written`] field), if any. Matching
    /// and the specialization's identity use the converted arguments
    /// ([`SpecInfo::args`], [`PartialSpecInfo::args`]).
    pub fn args_as_written(&self, spec: DeclId) -> Option<ArgListId> {
        self.args_as_written.get(&spec).copied()
    }

    /// Appends one declaration's written template arguments `(loc, args)`
    /// to the overflow table for canonical first declaration `first`, in
    /// source order (spec/ast.md §8.3, WP-3766).
    pub fn push_spec_written_args(&mut self, first: DeclId, loc: Loc, args: ArgListId) {
        self.spec_written_args.entry(first).or_default().push((loc, args));
    }

    /// Overflow per-declaration written template arguments recorded for
    /// `first`, if any (WP-3766). `None` for single-declaration entities
    /// that read `args_as_written` + `DeclNode::loc`.
    pub fn spec_written_args_extra(&self, first: DeclId) -> Option<&[(Loc, ArgListId)]> {
        self.spec_written_args.get(&first).map(Vec::as_slice)
    }

    /// Whether `first` has an entry in the overflow `spec_written_args`
    /// table (WP-3766).
    pub fn has_spec_written_args_extra(&self, first: DeclId) -> bool {
        self.spec_written_args.contains_key(&first)
    }

    /// Every entity with an overflow `spec_written_args` row (WP-3766).
    pub fn spec_written_args_extra_iter(
        &self,
    ) -> impl Iterator<Item = (DeclId, &[(Loc, ArgListId)])> + '_ {
        self.spec_written_args.iter().map(|(&d, v)| (d, v.as_slice()))
    }

    /// Appends one explicit instantiation's `(directive_loc, qualifier)` to
    /// `first`, in source order (spec/ast.md §4.2, WP-3721).
    pub fn push_explicit_inst_qualifier(
        &mut self,
        first: DeclId,
        directive_loc: Loc,
        nns: Option<NnsId>,
    ) {
        self.explicit_inst_qualifiers.entry(first).or_default().push((directive_loc, nns));
    }

    /// Explicit instantiations targeting `first`, in source order (WP-3721).
    pub fn explicit_inst_qualifiers(&self, first: DeclId) -> &[(Loc, Option<NnsId>)] {
        self.explicit_inst_qualifiers.get(&first).map_or(&[], Vec::as_slice)
    }

    /// Every entity with explicit instantiation qualifier records (WP-3721).
    pub fn explicit_inst_qualifiers_iter(
        &self,
    ) -> impl Iterator<Item = (DeclId, &[(Loc, Option<NnsId>)])> + '_ {
        self.explicit_inst_qualifiers.iter().map(|(&d, v)| (d, v.as_slice()))
    }

    /// Appends one explicit instantiation's `(directive_loc, ty)` to `first`,
    /// in source order (spec/ast.md §8.3, WP-3784).
    pub fn push_explicit_inst_type(&mut self, first: DeclId, directive_loc: Loc, ty: QualType) {
        self.explicit_inst_types.entry(first).or_default().push((directive_loc, ty));
    }

    /// Written declarator types of explicit instantiations targeting `first`,
    /// in source order (WP-3784).
    pub fn explicit_inst_types(&self, first: DeclId) -> &[(Loc, QualType)] {
        self.explicit_inst_types.get(&first).map_or(&[], Vec::as_slice)
    }

    /// Every entity with explicit instantiation written-type records (WP-3784).
    pub fn explicit_inst_types_iter(
        &self,
    ) -> impl Iterator<Item = (DeclId, &[(Loc, QualType)])> + '_ {
        self.explicit_inst_types.iter().map(|(&d, v)| (d, v.as_slice()))
    }

    /// The members explicitly instantiated right after `after`, in order.
    pub fn explicit_member_insts_after(&self, after: DeclId) -> &[DeclId] {
        self.explicit_member_insts.get(&after).map_or(&[], Vec::as_slice)
    }

    /// Every explicitly instantiated member (see `explicit_member_insts`),
    /// in no particular order.
    pub fn explicit_member_insts_all(&self) -> impl Iterator<Item = DeclId> + '_ {
        self.explicit_member_insts.values().flatten().copied()
    }

    /// Records that `decl`'s definition was instantiated by the
    /// end-of-translation-unit drain (see `end_of_tu_defs`).
    pub fn add_end_of_tu_def(&mut self, decl: DeclId) {
        self.end_of_tu_defs.push(decl);
    }

    /// The definitions instantiated at the end of the translation unit,
    /// in instantiation order.
    pub fn end_of_tu_defs(&self) -> &[DeclId] {
        &self.end_of_tu_defs
    }

    /// Records the final decision after all queued definitions have run.
    pub fn set_skipped_checks(&mut self, checks: FxHashMap<DeclId, SkippedCheck>) {
        self.skipped_checks = checks;
        self.skipped_by_referrer = std::sync::OnceLock::new();
        if !self.skipped_checks.is_empty() {
            self.checks_by_referrer();
        }
    }

    fn checks_by_referrer(&self) -> &FxHashMap<DeclId, DeclId> {
        self.skipped_by_referrer.get_or_init(|| {
            let mut index = FxHashMap::default();
            for (&check, record) in &self.skipped_checks {
                for &caller in &record.referrers {
                    // A caller may name several checks. Choose in declaration
                    // order so the diagnostic is independent of map order.
                    let d = index.entry(caller).or_insert(check);
                    if check.index() < d.index() {
                        *d = check;
                    }
                }
            }
            index
        })
    }

    /// Whether the final drain left any check unmade.
    pub fn has_skipped_checks(&self) -> bool {
        !self.skipped_checks.is_empty()
    }

    /// The unmade check made necessary by a use of this function (itself
    /// or a direct referrer). The first declaration keys the diagnostic.
    pub fn skipped_for(&self, first: DeclId) -> Option<(DeclId, &SkippedCheck)> {
        if self.skipped_checks.is_empty() {
            return None;
        }
        if let Some(check) = self.skipped_check(first) {
            return Some((first, check));
        }
        let &leaf = self.checks_by_referrer().get(&first)?;
        Some((leaf, &self.skipped_checks[&leaf]))
    }

    /// A check left uninstantiated. Nothing emitted may name it.
    pub fn skipped_check(&self, first: DeclId) -> Option<&SkippedCheck> {
        self.skipped_checks.get(&first)
    }

    /// The direct referrers of checks left uninstantiated.
    pub fn skipped_referrers(&self) -> impl Iterator<Item = DeclId> + '_ {
        self.skipped_checks.values().flat_map(|h| h.referrers.iter().copied())
    }

    /// Records that variable `var`'s definition was instantiated at a
    /// reference inside (or, when `after`, after) namespace member
    /// `anchor` (see `ref_var_insts`).
    pub fn add_ref_var_inst(&mut self, anchor: DeclId, after: bool, var: DeclId) {
        self.ref_var_insts.push((anchor, after, var));
    }

    /// The variable definitions instantiated at a reference, in order,
    /// as `(anchor, after, variable)` (see `ref_var_insts`).
    pub fn ref_var_insts(&self) -> &[(DeclId, bool, DeclId)] {
        &self.ref_var_insts
    }

    /// Records the pattern of an instantiated decl that has no
    /// [`TemplLink`] (fields, enumerators, parameters, typedefs, locals).
    pub fn set_instantiated_from(&mut self, inst: DeclId, pattern: DeclId) {
        let _ = self.instantiated_from.insert(inst, pattern);
    }

    /// Forgets the pattern recorded for `inst`: a member template of a
    /// class template specialization that was itself specialized
    /// (`template<> template<class U> struct A<int>::B {...}`,
    /// [temp.expl.spec]/16) is no longer instantiated from the member
    /// template of the class template's pattern.
    pub fn clear_instantiated_from(&mut self, inst: DeclId) {
        let _ = self.instantiated_from.remove(&inst);
    }

    /// The pattern recorded by [`TemplateTables::set_instantiated_from`].
    pub fn instantiated_from_map(&self, inst: DeclId) -> Option<DeclId> {
        self.instantiated_from.get(&inst).copied()
    }

    /// Partial specialization record `i`.
    pub fn partial(&self, i: u32) -> Option<&PartialSpecInfo> {
        self.partials.get(i as usize)
    }

    /// Number of recorded partial specializations in the unit.
    pub fn partial_count(&self) -> usize {
        self.partials.len()
    }

    /// The prefilter shapes of partial `p`'s arguments.
    pub fn partial_shapes(&self, p: &PartialSpecInfo) -> &[ArgShape] {
        &self.shapes[p.shapes as usize..(p.shapes + p.shapes_len) as usize]
    }

    /// The partial specializations of `template` (its first decl), in
    /// declaration order, as indices for [`TemplateTables::partial`].
    pub fn partials_of(&self, template: DeclId) -> &[u32] {
        self.partials_of.get(&template).map_or(&[], Vec::as_slice)
    }

    /// The partial specialization of `template` with canonical arguments
    /// `canonical`.
    pub fn find_partial(&self, template: DeclId, canonical: ArgListId) -> Option<u32> {
        self.partial_map.get(&(template, canonical)).copied()
    }

    /// The template parameter object holding class-type value `v`
    /// ([temp.param]/8), if one was created.
    pub fn param_object(&self, v: ConstValueId) -> Option<DeclId> {
        self.param_objects.get(&v).copied()
    }

    /// The value of template parameter object `d`.
    pub fn param_object_value(&self, d: DeclId) -> Option<ConstValueId> {
        self.param_object_values.get(&d).copied()
    }

    /// True if no entity has suppressed unnamed-local-class window tags
    /// (O(1) fast path for the mangler, WP-4263).
    pub fn anon_window_tags_empty(&self) -> bool {
        self.anon_window_tags.is_empty()
    }

    /// The `ListId` of suppressed unnamed-local-class `DeclId`s for
    /// canonical entity `first`, if any (WP-4263).
    pub fn anon_window_tags_of(&self, first: DeclId) -> Option<ListId> {
        self.anon_window_tags.get(first).copied()
    }

    /// Records or updates the suppressed unnamed-local-class `ListId` for
    /// canonical entity `first` (WP-4263).
    pub fn set_anon_window_tags(&mut self, first: DeclId, tags: ListId) {
        if !self.anon_window_tags.refine(first, tags) {
            let _ = self.anon_window_tags.insert(first, tags);
        }
    }

    /// `h` with `DEPENDENT_CTX` added while inside a template.
    pub(crate) fn dependent_head(&self, mut h: DeclHead) -> DeclHead {
        if self.dependent_depth > 0 {
            h.flags = h.flags.with(DeclFlags::DEPENDENT_CTX);
        }
        h
    }
}

impl HeapSize for TemplateTables {
    fn heap_bytes(&self) -> MemReport {
        let mut r = MemReport::new();
        r.push(MemRow::of_vec("templ.param_lists", &self.param_lists));
        r.push(MemRow::of_vec("templ.infos", &self.infos));
        r.push(MemRow::of_vec("templ.parms", &self.parms));
        r.push(MemRow::of_vec("templ.requirements", &self.requirements));
        r.push(MemRow::of_vec("templ.requires", &self.requires));
        r.push(self.defaults.mem_row());
        r.push(self.inherited_defaults.mem_row());
        r.push(self.trailing_requires.mem_row());
        let mut row = self.pattern_mem_inits.mem_row();
        let deep = self
            .pattern_mem_inits
            .iter()
            .map(|(_, p)| {
                p.inits.len() * size_of::<PatternMemInit>()
                    + p.inits
                        .iter()
                        .map(|m| match &m.init {
                            PatternMemInitArgs::Paren { args, .. } => args.len() * 4,
                            PatternMemInitArgs::List(_) => 0,
                        })
                        .sum::<usize>()
            })
            .sum::<usize>() as u64;
        row.live_bytes += deep;
        row.reserved_bytes += deep;
        r.push(row);
        r.push(self.expr_targs.mem_row());
        r.push(self.expr_begin.mem_row());
        r.push(self.size_of_pack_origin.mem_row());
        r.push(self.size_of_pack_partial.mem_row());
        r.push(self.pack_index_origin.mem_row());
        r.push(self.pack_index_written.mem_row());
        r.push(self.member_op_loc.mem_row());
        r.push(self.pseudo_dtor_name.mem_row());
        r.push(self.pseudo_dtor_first.mem_row());
        r.push(self.template_kw.mem_row());
        r.push(self.unresolved_found.mem_row());
        r.push(self.dependent_using_owner.mem_row());
        r.push(self.dependent_member_found.mem_row());
        r.push(self.anon_window_tags.mem_row());
        r.push(self.expr_nns.mem_row());
        self.oper_lookups.mem_rows(&mut r);
        r.push(MemRow::of_vec("templ.specs", &self.specs));
        r.push(MemRow::of_vec("templ.member_specs", &self.member_specs));
        r.push(MemRow::of_vec("templ.end_of_tu_defs", &self.end_of_tu_defs));
        r.push(MemRow::of_vec("templ.ref_var_insts", &self.ref_var_insts));
        r.push(MemRow::of_set("templ.preferred_named", &self.preferred_named));
        r.push(MemRow::of_map("templ.specializations", &self.specializations));
        let order = self.spec_order.values().map(|v| v.capacity() * 4).sum::<usize>() as u64;
        let mut row = MemRow::of_map("templ.spec_order", &self.spec_order);
        row.live_bytes += order;
        row.reserved_bytes += order;
        r.push(row);
        r.push(MemRow::of_map("templ.instantiated_from", &self.instantiated_from));
        r.push(MemRow::of_map("templ.member_map", &self.member_map));
        r.push(MemRow::of_vec("templ.partials", &self.partials));
        r.push(MemRow::of_vec("templ.partial_shapes", &self.shapes));
        let order = self.partials_of.values().map(|v| v.capacity() * 4).sum::<usize>() as u64;
        let mut row = MemRow::of_map("templ.partials_of", &self.partials_of);
        row.live_bytes += order;
        row.reserved_bytes += order;
        r.push(row);
        r.push(MemRow::of_map("templ.partial_map", &self.partial_map));
        r.push(MemRow::of_map("templ.param_objects", &self.param_objects));
        r.push(MemRow::of_map("templ.param_object_values", &self.param_object_values));
        r.push(MemRow::of_map("templ.written_args", &self.written_args));
        r.push(MemRow::of_map("templ.args_as_written", &self.args_as_written));
        let swa_live = self
            .spec_written_args
            .values()
            .map(|v| v.len() * size_of::<(Loc, ArgListId)>())
            .sum::<usize>() as u64;
        let swa_res = self
            .spec_written_args
            .values()
            .map(|v| v.capacity() * size_of::<(Loc, ArgListId)>())
            .sum::<usize>() as u64;
        let mut row = MemRow::of_map("templ.spec_written_args", &self.spec_written_args);
        row.live_bytes += swa_live;
        row.reserved_bytes += swa_res;
        r.push(row);
        let eit_live = self
            .explicit_inst_types
            .values()
            .map(|v| v.len() * size_of::<(Loc, QualType)>())
            .sum::<usize>() as u64;
        let eit_res = self
            .explicit_inst_types
            .values()
            .map(|v| v.capacity() * size_of::<(Loc, QualType)>())
            .sum::<usize>() as u64;
        let mut row = MemRow::of_map("templ.explicit_inst_types", &self.explicit_inst_types);
        row.live_bytes += eit_live;
        row.reserved_bytes += eit_res;
        r.push(row);
        r
    }
}

/// Written template argument lists of an explicit specialization or
/// explicit instantiation entity in source order, each paired with the
/// template-name location of the declaration that wrote it (spec/ast.md
/// §8.3, WP-3766).
///
/// Covers only declarations that write a template argument list (deduced
/// explicit specializations and deduced explicit instantiations are omitted;
/// a written `f<>` produces an empty-list entry). Dereferences to
/// `&[(Loc, ArgListId)]`; `PartialEq` compares slice contents regardless of
/// storage variant.
#[derive(Clone, Debug)]
pub enum SpecWrittenArgs<'a> {
    /// Zero or more entries borrowed directly from [`TemplateTables`].
    Borrowed(&'a [(Loc, ArgListId)]),
    /// One entry reconstructed from the single declaration's `loc` and
    /// `args_as_written` without an extra table entry.
    One([(Loc, ArgListId); 1]),
    /// Multiple entries gathered from a multi-declaration redeclaration
    /// chain (such as redeclared function template explicit
    /// specializations).
    Owned(Vec<(Loc, ArgListId)>),
}

impl PartialEq for SpecWrittenArgs<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for SpecWrittenArgs<'_> {}

impl SpecWrittenArgs<'_> {
    /// View the written argument lists as a slice in source order.
    pub fn as_slice(&self) -> &[(Loc, ArgListId)] {
        match self {
            Self::Borrowed(s) => s,
            Self::One(a) => a.as_slice(),
            Self::Owned(v) => v.as_slice(),
        }
    }
}

impl core::ops::Deref for SpecWrittenArgs<'_> {
    type Target = [(Loc, ArgListId)];

    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl AsRef<[(Loc, ArgListId)]> for SpecWrittenArgs<'_> {
    fn as_ref(&self) -> &[(Loc, ArgListId)] {
        self.as_slice()
    }
}

impl<'a> IntoIterator for &'a SpecWrittenArgs<'_> {
    type Item = &'a (Loc, ArgListId);
    type IntoIter = core::slice::Iter<'a, (Loc, ArgListId)>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

/// True for the template decl kinds that carry a [`TemplateInfo`].
pub const fn is_template_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept
    )
}

/// True for the template parameter decl kinds.
pub const fn is_template_parm_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::TemplateTypeParm | DeclKind::NonTypeTemplateParm | DeclKind::TemplateTemplateParm
    )
}

impl Ast {
    /// The template info of template decl `d`.
    pub fn template_info(&self, d: DeclId) -> Option<&TemplateInfo> {
        let n = self.decls.get(d);
        if is_template_kind(n.kind()) { self.templates.info(n.data()) } else { None }
    }

    /// The parameter record of template parameter `d`.
    pub fn template_parm(&self, d: DeclId) -> Option<&TemplateParmInfo> {
        let n = self.decls.get(d);
        if is_template_parm_kind(n.kind()) {
            self.templates.parms.get(n.data() as usize)
        } else {
            None
        }
    }

    /// The [`TemplLink`] of `d` ([`TemplLink::NONE`] for kinds without
    /// one).
    pub fn templ_link(&self, d: DeclId) -> TemplLink {
        let link = match self.decls.get(d).kind().payload() {
            crate::decl::PayloadClass::Function => self.decls.function(d).map(|x| x.templ),
            crate::decl::PayloadClass::Var => self.decls.var(d).map(|x| x.templ),
            crate::decl::PayloadClass::Record => self.decls.record(d).map(|x| x.templ),
            crate::decl::PayloadClass::Enum => self.decls.enumeration(d).map(|x| x.templ),
            crate::decl::PayloadClass::Typedef => self.decls.typedef(d).map(|x| x.templ),
            _ => None,
        };
        link.unwrap_or(TemplLink::NONE)
    }

    /// The specialization record of `d` with its index, when `d` is a
    /// class, function or variable template specialization.
    pub fn spec_info(&self, d: DeclId) -> Option<(u32, &SpecInfo)> {
        match self.templ_link(d).get() {
            Some((TemplLinkKind::Specialization, i)) => Some((i, self.templates.spec(i)?)),
            _ => None,
        }
    }

    /// The `preferred_name` typedef type of class template specialization
    /// `decl`: the argument of a `preferred_name` attribute on a
    /// declaration of its template's pattern that names a typedef for
    /// `decl` (clang `printRecordBefore`'s `UsePreferredNames`).
    pub fn preferred_name_of(&self, decl: DeclId) -> Option<QualType> {
        let (_, info) = self.spec_info(decl)?;
        let me = self.first(decl);
        if !self.templates.is_preferred_named(me) {
            return None;
        }
        let pattern = self.template_info(info.template)?.pattern?;
        self.redecls_of(pattern).find_map(|r| {
            self.lists.iter::<crate::AttrId>(self.attrs.of_decl(r)).find_map(|a| {
                let n = self.attrs.get(a);
                let t = (n.kind == crate::attr::AttrKind::PREFERRED_NAME)
                    .then(|| QualType::from_raw(n.b))
                    .flatten()?;
                let r = self.types.as_record(t)?;
                (self.first(r) == me).then_some(t)
            })
        })
    }

    /// Whether a declaration of class template `tmpl`'s pattern carries a
    /// `preferred_name` attribute.
    pub fn has_preferred_name_attr(&self, tmpl: DeclId) -> bool {
        let Some(pattern) = self.template_info(tmpl).and_then(|i| i.pattern) else {
            return false;
        };
        self.redecls_of(pattern).any(|r| {
            self.decls.get(r).has(DeclFlags::HAS_ATTRS)
                && self
                    .lists
                    .iter::<crate::AttrId>(self.attrs.of_decl(r))
                    .any(|a| self.attrs.get(a).kind == crate::attr::AttrKind::PREFERRED_NAME)
        })
    }

    /// Writes template parameter `index` of template `associated` as
    /// clang prints a substituted pack's replaced parameter (its name,
    /// or `type-parameter-<index>` when it has none).
    pub fn write_replaced_param(&self, associated: DeclId, index: u32, out: &mut String) {
        let name = self
            .template_info(associated)
            .map(|i| *self.templates.param_list(i.params))
            .and_then(|l| self.lists.iter::<DeclId>(l.params).nth(index as usize))
            .and_then(|p| self.decls.get(p).name().as_ident())
            .map(|s| self.symbols().as_str(s))
            .filter(|s| !s.is_empty());
        if let Some(n) = name {
            out.push_str(n);
        } else {
            out.push_str("type-parameter-");
            out.push_str(&index.to_string());
        }
    }

    /// The template arguments a class template specialization's name
    /// prints with (`None` for other declarations).
    pub fn spec_print_args(&self, d: DeclId) -> Option<ArgListId> {
        if self.decls.get(d).kind() != DeclKind::CXXRecord {
            return None;
        }
        self.spec_info(d).map(|(_, s)| s.print_args)
    }

    /// Whether parameter `index` of template `t` (or of the template of
    /// specialization `t`) is a non-type parameter whose type is a
    /// placeholder, so its arguments print with their type (clang
    /// `TemplateParameterList::shouldIncludeTypeForArgument`).
    pub fn nttp_has_deduced_type(&self, t: DeclId, index: usize) -> bool {
        let t = self.spec_info(t).map_or(t, |(_, s)| s.template);
        let Some(info) = self.template_info(t) else { return false };
        let Some(p) =
            self.lists.iter::<DeclId>(self.templates.param_list(info.params).params).nth(index)
        else {
            return false;
        };
        if self.decls.get(p).kind() != DeclKind::NonTypeTemplateParm {
            return false;
        }
        let Some(q) = self.decls.get(p).ty() else { return false };
        let q = self.types.desugar_top(q);
        matches!(
            self.types.view(q.ty()),
            crate::types::TypeView::Auto { .. }
                | crate::types::TypeView::DeducedTemplateSpecialization { .. }
        )
    }

    /// The member record of `d` with its index, when `d` is a member of a
    /// class template specialization.
    pub fn member_spec_info(&self, d: DeclId) -> Option<(u32, &MemberSpecInfo)> {
        match self.templ_link(d).get() {
            Some((TemplLinkKind::MemberOfSpecialization, i)) => {
                Some((i, self.templates.member_spec(i)?))
            }
            _ => None,
        }
    }

    /// Whether variable `v`, declared outside its class without an
    /// initializer, is an explicit specialization of a static data member
    /// or of a static data member template, which is then a declaration,
    /// not a definition ([temp.expl.spec]/14; clang
    /// `VarDecl::isThisDeclarationADefinition` returns `DeclarationOnly`):
    /// `template<> int C<char>::n;` and `template<> const int S::v<int>;`
    /// are neither default-initialized nor emitted, and a later one with an
    /// initializer defines them. An in-class specialization (CWG 727, e.g.
    /// `template<> constexpr int v<int>;`) follows the ordinary in-class
    /// static member rules instead (`inline`/`constexpr` defines).
    pub fn is_member_spec_declaration(&self, v: DeclId) -> bool {
        if self.is_in_class_static(v) || self.decls.var(v).is_none_or(|x| x.init.is_some()) {
            return false;
        }
        let in_record = self
            .decls
            .get(v)
            .ctx()
            .is_some_and(|c| self.decls.get(c).kind() == DeclKind::CXXRecord);
        if !in_record {
            return false;
        }
        let explicit = SpecKind::ExplicitSpecialization;
        self.spec_info(v).is_some_and(|(_, i)| i.kind == explicit)
            || self.member_spec_info(self.first(v)).is_some_and(|(_, i)| i.kind == explicit)
    }

    /// Whether `p` and `q` are one written template parameter: written at
    /// one place, or the parameters at one index of two declarations of one
    /// template ([temp.decls]), of which the first counts. An instantiated
    /// member template's parameter is written where its pattern's is.
    pub(crate) fn same_written_parm(&self, p: DeclId, q: DeclId) -> bool {
        // No two parameters are written at one place: a token of a macro's
        // expansion or of a header read again has a location of its own.
        let place = |d: DeclId| self.decls.get(d).loc();
        let (a, b) = (place(p), place(q));
        if !a.is_valid() || !b.is_valid() {
            return false;
        }
        a == b || place(self.first_parm(p)) == place(self.first_parm(q))
    }

    /// The parameter at `p`'s index in the first declaration of its
    /// template. Walks every template: only for two spellings that differ
    /// in nothing but a parameter.
    fn first_parm(&self, p: DeclId) -> DeclId {
        let params = |l| self.lists.iter::<DeclId>(self.templates.param_list(l).params);
        let Some((t, i)) = self
            .templates
            .infos
            .iter()
            .find_map(|t| params(t.params).position(|x| x == p).map(|i| (t.decl, i)))
        else {
            return p;
        };
        self.template_info(self.first(t)).and_then(|t| params(t.params).nth(i)).unwrap_or(p)
    }

    /// The pattern `d` was instantiated from (spec/ast.md §8.2): a
    /// specialization's `from`, a member's `instantiated_from`, or the
    /// sparse map. A redeclaration sharing its member's link that was
    /// instantiated from a pattern declaration of its own (a static data
    /// member definition instantiated from the out-of-line definition,
    /// WP-5090) reaches that declaration through the sparse map.
    pub fn instantiated_from(&self, d: DeclId) -> Option<DeclId> {
        match self.templ_link(d).get() {
            Some((TemplLinkKind::Specialization, i)) => self
                .templates
                .spec(i)
                .map(|s| s.from)
                .filter(|&f| !is_template_kind(self.decls.get(f).kind())),
            Some((TemplLinkKind::MemberOfSpecialization, i)) => {
                let own =
                    if self.first(d) == d { None } else { self.templates.instantiated_from_map(d) };
                own.or_else(|| self.templates.member_spec(i).map(|s| s.instantiated_from))
            }
            _ => self.templates.instantiated_from_map(d),
        }
    }

    /// The pattern of a class-scope explicit specialization redeclared
    /// by instantiating its enclosing class ([temp.expl.spec]/2, CWG 727),
    /// for a member class, function, or variable template specialization
    /// (e.g. `O<char>::I<int>`, `O<char>::mt<int>()`, `Q<char>::v<int>`).
    /// A user-written explicit specialization points to itself (for a class
    /// or variable) or to its template (for a function), returning `None`.
    pub fn class_scope_specialization_pattern(&self, d: DeclId) -> Option<DeclId> {
        let first = self.first(d);
        let (_, info) = self.spec_info(first)?;
        (info.kind == SpecKind::ExplicitSpecialization
            && info.from != first
            && !is_template_kind(self.decls.get(info.from).kind()))
        .then_some(info.from)
    }

    /// Whether `d` (`TemplLinkKind::MemberOfSpecialization`) has a
    /// user-written out-of-class definition (e.g. `int O<char>::I<int>::nf() {}`,
    /// `int O<char>::I<int>::sd = 4;`, `struct O<char>::I<int>::Inner { ... };`,
    /// `[temp.expl.spec]/5`): a member of an instantiated class-scope explicit
    /// specialization defined at namespace scope without `template<>`. Such a
    /// definition is an ordinary non-template definition, not instantiated from
    /// a pattern and not governed by an enclosing explicit instantiation.
    pub fn has_written_out_of_class_member_def(&self, d: DeclId) -> bool {
        use crate::decl::{Defaulted, PayloadClass};
        let first = self.first(d);
        if self.member_spec_info(first).is_none() {
            return false;
        }
        let owner = self.decls.get(first).ctx();
        self.redecls_of(first).any(|r| {
            r != first
                && self.decls.lexical_ctx(r) != owner
                && self.decls.get(r).misc().friend() == FriendKind::None
                && self.instantiated_from(r).is_none()
                && match self.decls.get(r).kind() {
                    DeclKind::Var => !self.is_in_class_static(r) && self.is_var_definition(r),
                    DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization => {
                        self.definition(first) == Some(r)
                    }
                    k if k.payload() == PayloadClass::Function => {
                        self.decls.function(r).is_some_and(|f| {
                            f.body.is_some() || f.spec.defaulted() == Defaulted::Explicit
                        })
                    }
                    _ => false,
                }
        })
    }

    /// Whether `d`, or the pattern it was instantiated from (through
    /// enclosing instantiations), is declared with clang's
    /// `exclude_from_explicit_instantiation` on any of its declarations:
    /// an explicit instantiation of its class neither instantiates nor
    /// suppresses it, so it stays an implicit instantiation (clang
    /// `InstantiateClassMembers`; libc++'s `_LIBCPP_HIDE_FROM_ABI`).
    pub fn excluded_from_explicit_instantiation(&self, d: DeclId) -> bool {
        let mut cur = Some(d);
        for _ in 0..16 {
            let Some(x) = cur else { return false };
            let marked = self.redecls_of(x).any(|r| {
                self.lists.iter::<crate::AttrId>(self.attrs.of_decl(r)).any(|a| {
                    self.attrs.get(a).kind
                        == crate::attr::AttrKind::EXCLUDE_FROM_EXPLICIT_INSTANTIATION
                })
            });
            if marked {
                return true;
            }
            cur = self.instantiated_from(self.first(x));
        }
        false
    }

    /// The explicit instantiation kind that governs variable or function
    /// `d`: its own, else that of the innermost explicitly instantiated
    /// or specialized enclosing class (clang propagates the class's kind
    /// to its members in `InstantiateClassMembers`, [temp.explicit]/10).
    /// `None` when implicit, an explicit specialization, or excluded from
    /// explicit instantiation (itself or a member class on the way).
    pub fn governing_explicit_inst_kind(&self, d: DeclId) -> Option<SpecKind> {
        self.governing_explicit_inst(d).map(|(_, k)| k)
    }

    /// [`Self::governing_explicit_inst_kind`] at `-fclang-compat=<clang_compat>`.
    pub fn governing_explicit_inst_kind_compat(
        &self,
        d: DeclId,
        clang_compat: u32,
    ) -> Option<SpecKind> {
        self.governing_explicit_inst_compat(d, clang_compat).map(|(_, k)| k)
    }

    /// [`Self::governing_explicit_inst_kind`] with the declaration whose
    /// kind it is: `d`'s first declaration, or the enclosing class
    /// specialization (or member class) whose explicit instantiation
    /// covers it.
    pub fn governing_explicit_inst(&self, d: DeclId) -> Option<(DeclId, SpecKind)> {
        self.governing_explicit_inst_compat(d, 22)
    }

    /// [`Self::governing_explicit_inst`] at `-fclang-compat=<clang_compat>`:
    /// clang 19's `InstantiateClassMembers` governed class-scope explicit
    /// specializations of member function templates under an enclosing
    /// class's explicit instantiation, whereas clang 22 leaves them out
    /// ([temp.explicit]/10). Member variable template specializations are
    /// left out in both.
    pub fn governing_explicit_inst_compat(
        &self,
        d: DeclId,
        clang_compat: u32,
    ) -> Option<(DeclId, SpecKind)> {
        let first = self.first(d);
        let explicit = |k: SpecKind| match k {
            SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition => Some(Some(k)),
            SpecKind::ExplicitSpecialization => Some(None),
            _ => None,
        };
        let with = |x: DeclId, k: Option<SpecKind>| k.map(|k| (x, k));
        let enclosing = |mut ctx: Option<DeclId>| {
            while let Some(c) = ctx {
                if !matches!(
                    self.decls.get(c).kind(),
                    DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
                ) {
                    break;
                }
                if self.member_spec_info(c).is_some()
                    && (self.excluded_from_explicit_instantiation(c)
                        || self.has_written_out_of_class_member_def(c))
                {
                    return None;
                }
                // An ordinary specialization of a member template
                // governs its own members ([temp.explicit]/10; WP-812).
                // A class-scope explicit specialization redeclared
                // with its enclosing class inherits that class's kind.
                if let Some((_, s)) = self.spec_info(c) {
                    if s.kind != SpecKind::ExplicitSpecialization
                        || self.class_scope_specialization_pattern(c).is_none()
                    {
                        return with(self.first(c), explicit(s.kind).flatten());
                    }
                    if self.excluded_from_explicit_instantiation(c) {
                        return None;
                    }
                }
                if let Some(k) = self.member_spec_info(c).and_then(|(_, m)| explicit(m.kind)) {
                    return with(self.first(c), k);
                }
                ctx = self.decls.get(c).ctx();
            }
            None
        };
        match self.templ_link(first).get() {
            Some((TemplLinkKind::MemberOfSpecialization, i)) => {
                if self
                    .templates
                    .member_spec(i)
                    .is_some_and(|m| m.kind == SpecKind::ExplicitSpecialization)
                    || self.has_written_out_of_class_member_def(first)
                {
                    return None;
                }
                if let Some(k) = self.templates.member_spec(i).and_then(|m| explicit(m.kind)) {
                    return with(first, k);
                }
                // A friend function is not a member ([class.friend]/6):
                // an explicit instantiation of the class that declares it
                // does not cover it ([temp.explicit]/12), even when its
                // first declaration is the instantiated friend (WP-1620).
                if self.excluded_from_explicit_instantiation(first)
                    || (self.decls.get(first).misc().friend() != FriendKind::None
                        && self.decls.function(first).is_some())
                {
                    return None;
                }
                enclosing(self.decls.get(first).ctx())
            }
            Some((TemplLinkKind::Specialization, _)) => {
                if clang_compat < 22
                    && self.decls.function(first).is_some()
                    && self.class_scope_specialization_pattern(first).is_some()
                    && !self.excluded_from_explicit_instantiation(first)
                {
                    enclosing(self.decls.get(first).ctx())
                } else {
                    with(first, self.spec_info(first).and_then(|(_, s)| explicit(s.kind)).flatten())
                }
            }
            _ => None,
        }
    }

    /// The partial specialization record of `d` with its index, when `d`
    /// is (a declaration of) a class template partial specialization.
    pub fn partial_spec_info(&self, d: DeclId) -> Option<(u32, &PartialSpecInfo)> {
        match self.templ_link(d).get() {
            Some((TemplLinkKind::PartialSpecialization, i)) => {
                Some((i, self.templates.partial(i)?))
            }
            _ => None,
        }
    }

    /// The template decl whose pattern is `d`.
    pub fn described_template(&self, d: DeclId) -> Option<DeclId> {
        let link = self.templ_link(d);
        match link.get() {
            Some((TemplLinkKind::Pattern, i)) => self.templates.info(i).map(|t| t.decl),
            _ => None,
        }
    }

    /// The name an `UnresolvedLookupExpr` looks up.
    ///
    /// # Panics
    /// If `e` is not an `UnresolvedLookupExpr`.
    pub fn unresolved_name(&self, e: ExprId) -> DeclName {
        let n = self.exprs.get(e);
        assert_eq!(n.kind(), ExprKind::UnresolvedLookupExpr, "not an UnresolvedLookupExpr");
        DeclName::from_raw(n.a()).unwrap_or(DeclName::EMPTY)
    }

    /// The member name a `CXXDependentScopeMemberExpr` names (an
    /// identifier, operator-function-id, conversion-function-id or
    /// destructor name, [expr.ref]/1).
    ///
    /// # Panics
    /// If `e` is not a `CXXDependentScopeMemberExpr`.
    pub fn dependent_member_name(&self, e: ExprId) -> DeclName {
        let n = self.exprs.get(e);
        assert_eq!(
            n.kind(),
            ExprKind::CXXDependentScopeMemberExpr,
            "not a CXXDependentScopeMemberExpr"
        );
        DeclName::from_raw(n.b()).unwrap_or(DeclName::EMPTY)
    }

    /// The name a `DependentScopeDeclRefExpr` names (an identifier,
    /// operator-function-id or conversion-function-id,
    /// [expr.prim.id.qual]/1); empty for any other expression.
    pub fn dependent_scope_ref_name(&self, e: ExprId) -> DeclName {
        let n = self.exprs.get(e);
        if n.kind() != ExprKind::DependentScopeDeclRefExpr {
            return DeclName::EMPTY;
        }
        DeclName::from_raw(n.b()).unwrap_or(DeclName::EMPTY)
    }

    /// The declarations an `UnresolvedLookupExpr` found.
    ///
    /// # Panics
    /// If `e` is not an `UnresolvedLookupExpr`.
    pub fn unresolved_decls(&self, e: ExprId) -> Vec<DeclId> {
        let n = self.exprs.get(e);
        assert_eq!(n.kind(), ExprKind::UnresolvedLookupExpr, "not an UnresolvedLookupExpr");
        self.lists.iter::<DeclId>(ListId::new(n.b())).collect()
    }

    /// The using-shadow through which lookup found element `i` of
    /// [`Self::unresolved_decls`] of `e` (clang's `FoundDecl` of
    /// `UnresolvedLookupExpr::decls()`; spec/ast.md §8.8). Total: `None`
    /// when `e` is not an `UnresolvedLookupExpr`, when `i` is not an
    /// index of its declarations, and when the element was not found
    /// through a using-declaration (a declaration of the scope searched,
    /// one a using-directive made visible, one no lookup found: a
    /// candidate added at instantiation, a set kiln forms without a
    /// lookup).
    pub fn unresolved_shadow(&self, e: ExprId, i: usize) -> Option<DeclId> {
        let n = self.exprs.get(e);
        if n.kind() != ExprKind::UnresolvedLookupExpr {
            return None;
        }
        let &found = self.templates.unresolved_found.get(e)?;
        let shadow = self.lists.iter::<DeclId>(found).nth(i)?;
        let target = self.lists.iter::<DeclId>(ListId::new(n.b())).nth(i)?;
        (shadow != target).then_some(shadow)
    }

    /// The declarations of `e` (as [`Self::unresolved_decls`], in that
    /// order), each with the using-shadow lookup found it through
    /// ([`Self::unresolved_shadow`]): empty when `e` is not an
    /// `UnresolvedLookupExpr` (spec/ast.md §8.8).
    pub fn unresolved_found_pairs(
        &self,
        e: ExprId,
    ) -> impl Iterator<Item = (DeclId, Option<DeclId>)> + '_ {
        let n = self.exprs.get(e);
        let decls = if n.kind() == ExprKind::UnresolvedLookupExpr {
            ListId::new(n.b())
        } else {
            ListId::EMPTY
        };
        let found =
            self.templates.unresolved_found.get(e).copied().filter(|_| decls != ListId::EMPTY);
        let mut found = found.map(|l| self.lists.iter::<DeclId>(l));
        self.lists.iter::<DeclId>(decls).map(move |d| {
            let f = found.as_mut().and_then(Iterator::next);
            (d, f.filter(|&f| f != d))
        })
    }

    /// The bound variable template (canonical first declaration) and optional
    /// `UsingShadow` that an `UnresolvedLookupExpr` variable-template-id names
    /// (`[temp.names]/2`, `[temp.dep.expr]/3`, spec/ast.md §8.8; WP-4809).
    ///
    /// Total: returns `Some((canonical_var_template, using_shadow))` iff `e`
    /// is an `UnresolvedLookupExpr` whose lookup found one declaration and
    /// stripping any using-shadow yields a `DeclKind::VarTemplate`. Returns
    /// `None` for every other expression kind, empty or multi-candidate
    /// overload sets, ambiguous lookups, function templates, and non-template
    /// variables.
    ///
    /// Shared with written-refs recording (`Sema::written_var_template`) so
    /// downstream consumers and written-refs follow one rule, including on
    /// instantiation, default-argument, and partial-specialization copies of
    /// the `UnresolvedLookupExpr` that carry no written-ref entry, and after
    /// PCH snapshot or module declaration image deserialization.
    #[must_use]
    pub fn unresolved_var_template_with_shadow(
        &self,
        e: ExprId,
    ) -> Option<(DeclId, Option<DeclId>)> {
        let n = self.exprs.get(e);
        if n.kind() != ExprKind::UnresolvedLookupExpr {
            return None;
        }
        let mut iter = self.lists.iter::<DeclId>(ListId::new(n.b()));
        let d = iter.next()?;
        if iter.next().is_some() {
            return None;
        }
        let t = self.strip_shadow(d);
        if self.decls.get(t).kind() != DeclKind::VarTemplate {
            return None;
        }
        let shadow = self
            .unresolved_shadow(e, 0)
            .filter(|&f| f != t && self.decls.get(f).kind() == DeclKind::UsingShadow)
            .or_else(|| (d != t).then_some(d));
        Some((self.first(t), shadow))
    }

    /// The bound variable template (canonical first declaration) that an
    /// `UnresolvedLookupExpr` variable-template-id names (spec/ast.md §8.8;
    /// WP-4809). Shorthand for
    /// [`Self::unresolved_var_template_with_shadow`]`(e).map(|(t, _)| t)`.
    #[must_use]
    pub fn unresolved_var_template(&self, e: ExprId) -> Option<DeclId> {
        self.unresolved_var_template_with_shadow(e).map(|(t, _)| t)
    }

    /// Records what lookup found for the declarations of unresolved
    /// lookup `e` (`found`, parallel to them; spec/ast.md §8.8): an
    /// element of `found` is kept when it is a using-shadow of the
    /// declaration at its index (the same entity), else the declaration
    /// stands for itself. Nothing is stored (and `false` returned) when
    /// `e` is not an `UnresolvedLookupExpr`, the lengths differ, no
    /// element is such a shadow, or `e` already has a record.
    pub fn note_unresolved_found(&mut self, e: ExprId, found: &[DeclId]) -> bool {
        let n = self.exprs.get(e);
        if n.kind() != ExprKind::UnresolvedLookupExpr || self.templates.unresolved_found.contains(e)
        {
            return false;
        }
        let decls: Vec<DeclId> = self.lists.iter::<DeclId>(ListId::new(n.b())).collect();
        if decls.len() != found.len() {
            return false;
        }
        let mut any = false;
        let kept: Vec<DeclId> = decls
            .iter()
            .zip(found)
            .map(|(&d, &f)| {
                let shadow = f != d
                    && matches!(
                        self.decls.get(f).kind(),
                        DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow
                    )
                    && self.first(self.strip_shadow(f)) == self.first(d);
                any |= shadow;
                if shadow { f } else { d }
            })
            .collect();
        if !any {
            return false;
        }
        let l = self.lists.push(&kept);
        self.templates.unresolved_found.insert(e, l).is_ok()
    }

    /// Records the enclosing class (`CXXRecord`) whose `UnresolvedUsingValue`
    /// or non-dependent base class an unqualified implicit
    /// `CXXDependentScopeMemberExpr` found at template definition time
    /// ([temp.dep.general]/4, [temp.dep.type]; WP-4773, WP-4802).
    pub fn note_dependent_using_owner(&mut self, e: ExprId, owner: DeclId) {
        let n = self.exprs.get(e);
        let implicit_base = match ExprId::from_raw(n.a()) {
            None => true,
            Some(b) => {
                self.exprs.get(b).kind() == ExprKind::CXXThisExpr && self.exprs.this_is_implicit(b)
            }
        };
        if n.kind() == ExprKind::CXXDependentScopeMemberExpr
            && implicit_base
            && !self.templates.expr_nns.contains(e)
            && self.decls.get(owner).kind() == DeclKind::CXXRecord
        {
            let _ = self.templates.dependent_using_owner.insert(e, owner);
        }
    }

    /// Definition-time found declarations (`UsingShadow` when found through a
    /// using-declaration, else the declaration itself) of dependent member
    /// reference `e` ([basic.scope.class]/2, [class.mem.general]/7,
    /// [temp.dep.expr], spec/ast.md §8.10; WP-4869).
    /// Total: returns an empty vector when `e` is not a
    /// `CXXDependentScopeMemberExpr` or has no recorded found set.
    #[must_use]
    pub fn dependent_member_found(&self, e: ExprId) -> Vec<DeclId> {
        let n = self.exprs.get(e);
        if n.kind() != ExprKind::CXXDependentScopeMemberExpr {
            return Vec::new();
        }
        match self.templates.dependent_member_found.get(e).copied() {
            Some(l) => self.lists.iter::<DeclId>(l).collect(),
            None => Vec::new(),
        }
    }

    /// Records the definition-time found declarations (`found.found`) for
    /// `CXXDependentScopeMemberExpr` `e` (spec/ast.md §8.10; WP-4869).
    /// Returns `false` without storing when `e` is not a
    /// `CXXDependentScopeMemberExpr`, `found` is empty, or `e` already has a
    /// recorded set.
    pub fn note_dependent_member_found(&mut self, e: ExprId, found: &[DeclId]) -> bool {
        let n = self.exprs.get(e);
        if n.kind() != ExprKind::CXXDependentScopeMemberExpr
            || found.is_empty()
            || self.templates.dependent_member_found.contains(e)
        {
            return false;
        }
        let l = self.lists.push(found);
        self.templates.dependent_member_found.insert(e, l).is_ok()
    }

    /// The requires-expression record of `RequiresExpr` `e`.
    pub fn requires_of(&self, e: ExprId) -> Option<&RequiresData> {
        let n = self.exprs.get(e);
        if n.kind() == ExprKind::RequiresExpr { self.templates.requires_data(n.b()) } else { None }
    }
}

/// The expression dependence of a template argument.
fn arg_deps(b: &AstBuilder<'_>, a: TemplateArg) -> ExprDeps {
    if let ArgView::Expr { expr, .. } = a.view() {
        return b.deps(expr);
    }
    let f = b.ast.types.arg_flags(a);
    let mut d = ExprDeps::NONE;
    if f.contains(TypeFlags::DEPENDENT) {
        d |= ExprDeps::VALUE_INST;
    }
    if f.contains(TypeFlags::INSTANTIATION_DEPENDENT) {
        d |= ExprDeps::INSTANTIATION;
    }
    if f.contains(TypeFlags::UNEXPANDED_PACK) {
        d |= ExprDeps::UNEXPANDED_PACK;
    }
    d
}

const DEP_ALL: ExprDeps = ExprDeps::TYPE_VALUE_INST;

/// The pack and error bits a nested-name-specifier contributes to the
/// expression it qualifies: `P::value` for a pack `P` contains an
/// unexpanded pack ([temp.variadic]/7).
fn nns_deps(b: &AstBuilder<'_>, nns: Option<NnsId>) -> ExprDeps {
    let Some(n) = nns else { return ExprDeps::NONE };
    let f = b.ast.types.nns_flags(n);
    let mut d = ExprDeps::NONE;
    if f.contains(TypeFlags::UNEXPANDED_PACK) {
        d |= ExprDeps::UNEXPANDED_PACK;
    }
    if f.contains(TypeFlags::CONTAINS_ERROR) {
        d |= ExprDeps::ERROR;
    }
    d
}

impl AstBuilder<'_> {
    // -------------------------------------------------------------------
    // template parameters and decls
    // -------------------------------------------------------------------

    /// A template parameter list.
    pub fn template_param_list(
        &mut self,
        template_loc: Loc,
        l_angle: Loc,
        r_angle: Loc,
        depth: u16,
        params: &[DeclId],
        requires: Option<ExprId>,
    ) -> TemplateParamListId {
        let params = self.ast.lists.push(params);
        let t = &mut self.ast.templates;
        t.param_lists.push(TemplateParamList {
            template_loc,
            l_angle,
            r_angle,
            depth,
            params,
            requires,
        });
        TemplateParamListId::new((t.param_lists.len() - 1) as u32)
    }

    fn parm(
        &mut self,
        h: DeclHead,
        kind: DeclKind,
        ty: Option<QualType>,
        info: TemplateParmInfo,
    ) -> DeclId {
        let i = self.ast.templates.parms.len() as u32;
        self.ast.templates.parms.push(info);
        let h = self.ast.templates.dependent_head(h);
        self.ast.decls.push(
            NewDecl {
                kind,
                flags: h.flags,
                misc: h.misc,
                name: h.name,
                ctx: Some(h.ctx),
                loc: h.loc,
                ty,
            },
            Payload::None(i),
        )
    }

    /// The template parameter object of type `ty` (`const T`) holding
    /// class-type value `v` ([temp.param]/8): one per value, in the
    /// translation unit but in no member list or lookup table (clang's
    /// `TemplateParamObjectDecl`).
    pub fn template_param_object(&mut self, ty: QualType, v: ConstValueId) -> DeclId {
        let key = self.ast.types.reflection_arg_key(v);
        if let Some(d) = self.ast.templates.param_object(key) {
            return d;
        }
        let d = self.ast.decls.push(
            NewDecl {
                kind: DeclKind::TemplateParamObject,
                flags: DeclFlags::IMPLICIT,
                misc: crate::decl::DeclMisc::default(),
                name: DeclName::EMPTY,
                ctx: Some(self.ast.tu),
                loc: Loc::INVALID,
                ty: Some(ty),
            },
            Payload::None(0),
        );
        self.ast.templates.param_objects.insert(key, d);
        self.ast.templates.param_object_values.insert(d, v);
        d
    }

    /// A type template parameter ([temp.param]/2); its declared type is the
    /// `TemplateTypeParm` type. Not a member of any list or lookup table:
    /// sema scopes it.
    pub fn template_type_parm(
        &mut self,
        h: DeclHead,
        depth: u16,
        index: u16,
        pack: bool,
        typename_kw: bool,
    ) -> DeclId {
        let d = self.ast.decls.next_id();
        let ty = self.ast.types.template_type_parm(d, depth.into(), index.into(), pack);
        let info = TemplateParmInfo {
            depth,
            index,
            pack,
            typename_kw,
            constraint: None,
            params: None,
            ttp_kind: TtpKind::Type,
        };
        self.parm(h, DeclKind::TemplateTypeParm, Some(QualType::unqual(ty)), info)
    }

    /// A non-type template parameter of type `ty` ([temp.param]/1).
    pub fn non_type_template_parm(
        &mut self,
        h: DeclHead,
        ty: QualType,
        depth: u16,
        index: u16,
        pack: bool,
    ) -> DeclId {
        let info = TemplateParmInfo {
            depth,
            index,
            pack,
            typename_kw: false,
            constraint: None,
            params: None,
            ttp_kind: TtpKind::Type,
        };
        self.parm(h, DeclKind::NonTypeTemplateParm, Some(ty), info)
    }

    /// A template template parameter with parameters `params`.
    pub fn template_template_parm(
        &mut self,
        h: DeclHead,
        params: TemplateParamListId,
        depth: u16,
        index: u16,
        pack: bool,
        typename_kw: bool,
    ) -> DeclId {
        let info = TemplateParmInfo {
            depth,
            index,
            pack,
            typename_kw,
            constraint: None,
            params: Some(params),
            ttp_kind: TtpKind::Type,
        };
        self.parm(h, DeclKind::TemplateTemplateParm, None, info)
    }

    /// Sets template template parameter `d`'s kind ([temp.param]/1).
    pub fn set_ttp_kind(&mut self, d: DeclId, k: TtpKind) {
        let i = self.ast.decls.get(d).data() as usize;
        if let Some(p) = self.ast.templates.parms.get_mut(i) {
            p.ttp_kind = k;
        }
    }

    /// Sets type parameter `d`'s immediately-declared constraint.
    pub fn set_parm_constraint(&mut self, d: DeclId, c: ExprId) {
        let i = self.ast.decls.get(d).data() as usize;
        if let Some(p) = self.ast.templates.parms.get_mut(i) {
            p.constraint = Some(c);
        }
    }

    /// Sets template parameter list `l`'s requires-clause ([temp.pre]/9;
    /// the declaration image's importer builds the clause after the
    /// list, spec/modules.md §11.11 "Constraints").
    pub fn set_param_list_requires(&mut self, l: TemplateParamListId, e: ExprId) {
        if let Some(p) = self.ast.templates.param_lists.get_mut(l.index() as usize) {
            p.requires = Some(e);
        }
    }

    /// Sets concept `d`'s constraint-expression ([temp.concept]/1; the
    /// declaration image's importer, after [`Self::concept_deferred`]).
    pub fn set_concept_constraint(&mut self, d: DeclId, e: ExprId) {
        let n = self.ast.decls.get(d);
        if n.kind() == DeclKind::Concept
            && let Some(i) = self.ast.templates.infos.get_mut(n.data() as usize)
        {
            i.constraint = Some(e);
        }
    }

    /// Sets template parameter `d`'s default argument.
    ///
    /// # Errors
    /// If `d` already has one (sema diagnoses "template parameter
    /// redefines default argument" first).
    pub fn set_template_default(
        &mut self,
        d: DeclId,
        a: TemplateArg,
    ) -> Result<(), crate::slot::AlreadySet> {
        let r = self.ast.templates.defaults.insert(d, a);
        if r.is_ok() {
            self.ast.decls.bump_decl_gen();
        }
        r
    }

    /// Records that parameter `d` inherits the default argument of
    /// parameter `from` of an earlier declaration of its template
    /// ([temp.param]/12); `from` owns the default (it has one in
    /// [`TemplateTables::defaults`]).
    ///
    /// # Errors
    /// If `d` already inherits one.
    pub fn set_inherited_template_default(
        &mut self,
        d: DeclId,
        from: DeclId,
    ) -> Result<(), crate::slot::AlreadySet> {
        let r = self.ast.templates.inherited_defaults.insert(d, from);
        if r.is_ok() {
            self.ast.decls.bump_decl_gen();
        }
        r
    }

    /// Adds a template pattern: pushed like [`AstBuilder::add`] but neither
    /// linked into a member list nor entered into lookup.
    pub(crate) fn add_pattern(
        &mut self,
        h: DeclHead,
        kind: DeclKind,
        ty: Option<QualType>,
        payload: Payload,
    ) -> DeclId {
        let h = self.ast.templates.dependent_head(h);
        let d = self.ast.decls.push(
            NewDecl {
                kind,
                flags: h.flags,
                misc: h.misc,
                name: h.name,
                ctx: Some(h.ctx),
                loc: h.loc,
                ty,
            },
            payload,
        );
        if let Some(lex) = h.lexical.filter(|&l| l != h.ctx) {
            self.ast.decls.set_lexical_ctx(d, lex).expect(crate::builder::FRESH_DECL);
        }
        d
    }

    /// The template decl of `kind` for `pattern` (created through
    /// [`TemplateTables::pattern_next`]): same name, contexts, location and
    /// access; it joins the member list and lookup in the pattern's place.
    /// `prev` is the template decl it redeclares.
    pub fn template_decl(
        &mut self,
        kind: DeclKind,
        pattern: DeclId,
        params: TemplateParamListId,
        prev: Option<DeclId>,
    ) -> DeclId {
        let n = *self.ast.decls.get(pattern);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let mut h = DeclHead::new(ctx, n.name(), n.loc());
        h.lexical = self.ast.decls.lexical_ctx(pattern);
        h.misc = n.misc();
        h.flags = n.flags().without(DeclFlags::HAS_LEXICAL_CTX.with(DeclFlags::DEPENDENT_CTX));
        let i = self.ast.templates.infos.len() as u32;
        let d = self.ast.decls.next_id();
        self.ast.templates.infos.push(TemplateInfo {
            decl: d,
            params,
            pattern: Some(pattern),
            constraint: None,
        });
        // The template decl sits in the scope enclosing its own head: it
        // is dependent only inside an outer template.
        let depth = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = depth.saturating_sub(1);
        let replaces = prev.and_then(|_| {
            let mut cur = self.ast.prev(pattern);
            while let Some(p) = cur {
                if self.ast.decls.get(p).misc().friend() != FriendKind::Declared
                    && let Some(t) = self.ast.described_template(p)
                {
                    return Some(t);
                }
                cur = self.ast.prev(p);
            }
            prev
        });
        let d2 = self.add(h, kind, None, Payload::None(i), replaces);
        self.ast.templates.dependent_depth = depth;
        debug_assert_eq!(d, d2);
        let linked = self.ast.decls.set_templ(pattern, TemplLink::new(TemplLinkKind::Pattern, i));
        self.mark_template_first(d, pattern, linked.is_ok());
        let pl = self.ast.templates.param_list(params).params;
        let ps: Vec<DeclId> = self.ast.lists.iter::<DeclId>(pl).collect();
        for p in ps {
            if self.ast.template_parm(p).is_some_and(|x| x.ttp_kind == TtpKind::Concept) {
                let _ = self.ast.templates.ttp_owner.insert(p, pattern);
            }
        }
        // A friend class template declared in a class template is a
        // template of the enclosing namespace, which stays independent.
        let friend_class = kind == DeclKind::ClassTemplate && n.misc().friend() != FriendKind::None;
        if self.ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX) && !friend_class {
            let first = prev.map_or(d, |p| self.ast.first(p));
            self.ast.types.mark_dependent_template(first);
        }
        d
    }

    /// A template decl for `pattern` that is neither a member nor a
    /// name (an implicit deduction guide, [over.match.class.deduct]/1):
    /// found only through the table that owns it. `pattern` is created
    /// through [`TemplateTables::pattern_next`].
    pub fn detached_template_decl(
        &mut self,
        kind: DeclKind,
        pattern: DeclId,
        params: TemplateParamListId,
    ) -> DeclId {
        let n = *self.ast.decls.get(pattern);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let mut h = DeclHead::new(ctx, n.name(), n.loc());
        h.misc = n.misc();
        h.flags = n.flags().without(DeclFlags::HAS_LEXICAL_CTX.with(DeclFlags::DEPENDENT_CTX));
        let i = self.ast.templates.infos.len() as u32;
        let d = self.ast.decls.next_id();
        self.ast.templates.infos.push(TemplateInfo {
            decl: d,
            params,
            pattern: Some(pattern),
            constraint: None,
        });
        let d2 = self.add_unregistered(h, kind, Payload::None(i), false);
        debug_assert_eq!(d, d2);
        let linked = self.ast.decls.set_templ(pattern, TemplLink::new(TemplLinkKind::Pattern, i));
        self.mark_template_first(d, pattern, linked.is_ok());
        d
    }

    /// Sets the `first` bit of template decl `d` when its pattern is its
    /// entity's first declaration and describes `d` ([`Ast::first`] of a
    /// template is the template its pattern's first declaration
    /// describes).
    fn mark_template_first(&mut self, d: DeclId, pattern: DeclId, linked: bool) {
        if linked && self.ast.decls.get(pattern).misc().is_first() {
            self.ast.decls.mark_first(d);
        }
    }

    /// A concept ([temp.concept]): `template<params> concept C = e;`.
    pub fn concept(&mut self, h: DeclHead, params: TemplateParamListId, e: ExprId) -> DeclId {
        self.concept_with(h, params, Some(e))
    }

    /// A concept whose constraint-expression is set later
    /// ([`Self::set_concept_constraint`]; the declaration image's
    /// importer builds expressions after declarations).
    pub fn concept_deferred(&mut self, h: DeclHead, params: TemplateParamListId) -> DeclId {
        self.concept_with(h, params, None)
    }

    fn concept_with(
        &mut self,
        h: DeclHead,
        params: TemplateParamListId,
        e: Option<ExprId>,
    ) -> DeclId {
        let i = self.ast.templates.infos.len() as u32;
        let d = self.ast.decls.next_id();
        self.ast.templates.infos.push(TemplateInfo {
            decl: d,
            params,
            pattern: None,
            constraint: e,
        });
        let depth = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = depth.saturating_sub(1);
        let d2 = self.add(h, DeclKind::Concept, None, Payload::None(i), None);
        self.ast.templates.dependent_depth = depth;
        debug_assert_eq!(d, d2);
        // No pattern: a concept is its own first declaration.
        self.ast.decls.mark_first(d);
        d2
    }

    /// The specialization `template<args>` of class template `template`
    /// (sema-templates.md §4.2, clang's `ClassTemplateSpecializationDecl`):
    /// a `CXXRecord` with a [`TemplLink::Specialization`] link
    /// (`SpecKind::Undeclared`), in the template's semantic context but
    /// neither a member nor a name. `canonical` is
    /// `types.canonical_args(args)`; the caller has probed
    /// [`TemplateTables::find_spec`] first.
    pub fn class_spec(
        &mut self,
        template: DeclId,
        args: ArgListId,
        canonical: ArgListId,
        tag: crate::decl::TagKind,
    ) -> DeclId {
        let tmpl = self.ast.first(template);
        let n = *self.ast.decls.get(tmpl);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let dep = self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX);
        let mut h = DeclHead::new(ctx, n.name(), n.loc());
        h.misc = n.misc();
        let i = self.ast.templates.specs.len() as u32;
        let d = self.ast.decls.next_id();
        let ty = QualType::unqual(self.ast.types.record_type_dependent(d, dep));
        let redecl = crate::decl::Redecl { prev: None, group: self.ast.redecls.new_group(d) };
        let payload = Payload::Record(crate::decl::RecordData {
            redecl,
            members: Members::default(),
            bases: ListId::EMPTY,
            defn: crate::decl::DefinitionBits::empty(),
            templ: TemplLink::new(TemplLinkKind::Specialization, i),
            lambda: None,
            tag,
        });
        // Specializations of a non-dependent template are never
        // dependent-context decls even when formed while parsing a template;
        // a class-scope explicit specialization of a member template (CWG 727)
        // inherits its enclosing template's dependent context ([temp.dep.type]).
        let depth = std::mem::replace(&mut self.ast.templates.dependent_depth, u32::from(dep));
        let d2 = self.add_pattern(h, DeclKind::CXXRecord, Some(ty), payload);
        self.ast.templates.dependent_depth = depth;
        debug_assert_eq!(d, d2);
        self.ast.templates.specs.push(SpecInfo {
            template: tmpl,
            args,
            kind: SpecKind::Undeclared,
            from: tmpl,
            from_args: None,
            point_of_instantiation: Loc::INVALID,
            print_args: args,
            defaulted: 0,
        });
        let _ = self.ast.templates.specializations.insert((tmpl, canonical), d);
        self.ast.templates.spec_order.entry(tmpl).or_default().push(d);
        d
    }

    /// A redeclaration (or definition) of class template explicit
    /// specialization `spec` written in lexical context `lexical` at `loc`
    /// with class-key `tag` ([temp.expl.spec]; WP-3874): joins `spec`'s
    /// redeclaration chain, shares `spec`'s [`TemplLink::Specialization`] and
    /// record type, is listed in `lexical`'s member list, and is entered into
    /// no lookup table (lookup finds the template).
    pub fn class_spec_redecl(
        &mut self,
        spec: DeclId,
        lexical: DeclId,
        loc: Loc,
        tag: crate::decl::TagKind,
    ) -> DeclId {
        self.class_inst_redecl(spec, lexical, loc, tag, false, None)
    }

    /// Redeclaration of class specialization or member class `spec` written
    /// in lexical context `lexical` at `loc` with class-key `tag` (WP-4738).
    /// When `directive_only` is true, marks the redeclaration as a kiln-only
    /// explicit-instantiation directive (kept in `members(lexical)`, hidden
    /// from `-fdump-ast`). `dump_kind` optionally overrides the `-fdump-ast`
    /// specialization-kind word for no-effect class explicit instantiations
    /// following an explicit specialization.
    pub fn class_inst_redecl(
        &mut self,
        spec: DeclId,
        lexical: DeclId,
        loc: Loc,
        tag: crate::decl::TagKind,
        directive_only: bool,
        dump_kind: Option<bool>,
    ) -> DeclId {
        let first = self.ast.first(spec);
        let prev = self.ast.latest(first);
        let n = *self.ast.decls.get(first);
        let templ = self.ast.decls.record(first).map_or(TemplLink::NONE, |r| r.templ);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let dep = self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX);
        let mut h = DeclHead::new(ctx, n.name(), loc);
        h.misc = n
            .misc()
            .with_friend(FriendKind::None)
            .with_expl_inst_directive(directive_only)
            .with_expl_inst_dump_kind(dump_kind);
        if lexical != ctx {
            h.lexical = Some(lexical);
        }
        let ty =
            self.ast.decls.get(first).ty().unwrap_or_else(|| {
                QualType::unqual(self.ast.types.record_type_dependent(first, dep))
            });
        let redecl = self.redecl_link(Some(prev));
        let payload = Payload::Record(crate::decl::RecordData {
            redecl,
            members: Members::default(),
            bases: ListId::EMPTY,
            defn: crate::decl::DefinitionBits::empty(),
            templ,
            lambda: None,
            tag,
        });
        let depth = std::mem::replace(&mut self.ast.templates.dependent_depth, u32::from(dep));
        let d = self.add_pattern(h, DeclKind::CXXRecord, Some(ty), payload);
        self.ast.templates.dependent_depth = depth;
        if self.ast.decls.member_list(lexical).is_some() {
            self.ast.decls.append_member(lexical, d);
        }
        d
    }

    /// The class template partial specialization `template<params> class
    /// X<args>` ([temp.spec.partial], sema-templates.md §4.1): a
    /// `CXXRecord` named like the primary `template`, in its semantic
    /// context, a member of `h.lexical` but not a name, with a
    /// [`TemplLinkKind::PartialSpecialization`] link to its
    /// [`PartialSpecInfo`]. The argument shapes of the
    /// matching prefilter (§4.4) are computed here. The caller has probed
    /// [`TemplateTables::find_partial`] first.
    pub fn class_partial_spec(
        &mut self,
        h: DeclHead,
        template: DeclId,
        params: TemplateParamListId,
        args: ArgListId,
        tag: crate::decl::TagKind,
    ) -> DeclId {
        let tmpl = self.ast.first(template);
        let canonical = self.ast.types.canonical_args(args);
        let i = self.ast.templates.partials.len() as u32;
        let d = self.ast.decls.next_id();
        let ty = QualType::unqual(self.ast.types.record_type(d));
        let redecl = crate::decl::Redecl { prev: None, group: self.ast.redecls.new_group(d) };
        let payload = Payload::Record(crate::decl::RecordData {
            redecl,
            members: Members::default(),
            bases: ListId::EMPTY,
            defn: crate::decl::DefinitionBits::empty(),
            templ: TemplLink::new(TemplLinkKind::PartialSpecialization, i),
            lambda: None,
            tag,
        });
        let d2 = self.add_partial(
            h,
            tmpl,
            params,
            args,
            canonical,
            DeclKind::CXXRecord,
            ty,
            payload,
            None,
        );
        debug_assert_eq!(d, d2);
        d
    }

    /// Redeclares class template partial specialization `prev` (row
    /// `prev_index`) with its own template-head `params`, converted
    /// arguments `args`, and class-key `tag` (WP-3740): links into
    /// `prev`'s redeclaration chain, keeps its own [`PartialSpecInfo`],
    /// and updates `partials_of` in place so matching and ordering use
    /// the most recent declaration's head.
    #[allow(clippy::too_many_arguments)]
    pub fn class_partial_spec_redecl(
        &mut self,
        h: DeclHead,
        template: DeclId,
        params: TemplateParamListId,
        args: ArgListId,
        tag: crate::decl::TagKind,
        prev: DeclId,
        prev_index: u32,
    ) -> DeclId {
        let tmpl = self.ast.first(template);
        let canonical = self.ast.types.canonical_args(args);
        let i = self.ast.templates.partials.len() as u32;
        let first = self.ast.first(prev);
        let ty = self
            .ast
            .decls
            .get(first)
            .ty()
            .unwrap_or_else(|| QualType::unqual(self.ast.types.record_type(first)));
        let redecl = self.redecl_link(Some(prev));
        let payload = Payload::Record(crate::decl::RecordData {
            redecl,
            members: Members::default(),
            bases: ListId::EMPTY,
            defn: crate::decl::DefinitionBits::empty(),
            templ: TemplLink::new(TemplLinkKind::PartialSpecialization, i),
            lambda: None,
            tag,
        });
        self.add_partial(
            h,
            tmpl,
            params,
            args,
            canonical,
            DeclKind::CXXRecord,
            ty,
            payload,
            Some(prev_index),
        )
    }

    /// Pushes partial specialization decl `payload` (whose
    /// [`TemplLinkKind::PartialSpecialization`] link is the next
    /// [`PartialSpecInfo`]), appends it to its lexical member list, and
    /// registers it with the matching prefilter shapes (§4.4). When
    /// `prev_index` is `Some(old)`, replaces `old` in place in
    /// `partials_of` (and `partial_map`) so matching sees the most recent
    /// declaration's head while preserving declaration order.
    #[allow(clippy::too_many_arguments)]
    fn add_partial(
        &mut self,
        h: DeclHead,
        tmpl: DeclId,
        params: TemplateParamListId,
        args: ArgListId,
        canonical: ArgListId,
        kind: DeclKind,
        ty: QualType,
        payload: Payload,
        prev_index: Option<u32>,
    ) -> DeclId {
        let i = self.ast.templates.partials.len() as u32;
        let lexical = h.lexical.unwrap_or(h.ctx);
        let d = self.add_pattern(h, kind, Some(ty), payload);
        if self.ast.decls.member_list(lexical).is_some() {
            self.ast.decls.append_member(lexical, d);
        }
        let first = self.ast.templates.shapes.len() as u32;
        let mut after_pack = false;
        for &a in self.ast.types.args(canonical) {
            let pack = match a.view() {
                ArgView::Type(q) => self.ast.types.kind(q.ty()) == TypeKind::PackExpansion,
                ArgView::TemplateExpansion { .. } | ArgView::Pack(_) => true,
                _ => false,
            } || self.ast.types.arg_flags(a).contains(TypeFlags::UNEXPANDED_PACK);
            after_pack |= pack;
            let shape = if after_pack { ArgShape::Any } else { ArgShape::of(&self.ast.types, a) };
            self.ast.templates.shapes.push(shape);
        }
        let len = self.ast.templates.shapes.len() as u32 - first;
        let plist = self.ast.templates.param_list(params).params;
        let has_pack = self
            .ast
            .lists
            .iter::<DeclId>(plist)
            .any(|p| self.ast.template_parm(p).is_some_and(|i| i.pack));
        self.ast.templates.partials.push(PartialSpecInfo {
            partial: d,
            template: tmpl,
            params,
            args,
            canonical,
            has_pack,
            shapes: first,
            shapes_len: len,
        });
        if let Some(old) = prev_index {
            let list = self.ast.templates.partials_of.entry(tmpl).or_default();
            if let Some(slot) = list.iter_mut().find(|&&mut x| x == old) {
                *slot = i;
            } else {
                list.push(i);
            }
            match self.ast.templates.partial_map.get_mut(&(tmpl, canonical)) {
                Some(slot) if *slot == old => *slot = i,
                Some(_) => {}
                None => {
                    let _ = self.ast.templates.partial_map.insert((tmpl, canonical), i);
                }
            }
        } else {
            self.ast.templates.partials_of.entry(tmpl).or_default().push(i);
            let _ = self.ast.templates.partial_map.insert((tmpl, canonical), i);
        }
        d
    }

    /// The specialization `f<args>` of function template `template`
    /// ([temp.fct.spec], sema-templates.md §6.1, clang's
    /// `FunctionTemplateSpecializationInfo`): a function of the pattern's
    /// kind `kind` with function type `ty` and specifiers `spec`, linked
    /// [`TemplLink::Specialization`] (`SpecKind::Undeclared`), in the
    /// template's semantic context but neither a member nor a name.
    /// Parameters are attached afterwards ([`AstBuilder::set_params`]).
    /// `canonical` is `types.canonical_args(args)`; the caller has probed
    /// [`TemplateTables::find_spec`] first.
    pub fn function_spec(
        &mut self,
        template: DeclId,
        args: ArgListId,
        canonical: ArgListId,
        kind: DeclKind,
        ty: QualType,
        spec: crate::decl::FnSpec,
    ) -> DeclId {
        let tmpl = self.ast.first(template);
        let n = *self.ast.decls.get(tmpl);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let mut h = DeclHead::new(ctx, n.name(), n.loc());
        h.misc = n.misc();
        // The specialization of an implicit pattern (a generic lambda's
        // `__invoke` and conversion function) is implicit too (clang's
        // `TemplateDeclInstantiator` copies `isImplicit`): debug
        // information marks it artificial and locates neither its
        // declaration nor its parameters.
        if self
            .ast
            .template_info(tmpl)
            .and_then(|i| i.pattern)
            .is_some_and(|p| self.ast.decls.get(p).has(DeclFlags::IMPLICIT))
        {
            h = h.flags(DeclFlags::IMPLICIT);
        }
        let i = self.ast.templates.specs.len() as u32;
        let d = self.ast.decls.next_id();
        let redecl = crate::decl::Redecl { prev: None, group: self.ast.redecls.new_group(d) };
        let payload = Payload::Function(crate::decl::FunctionData {
            redecl,
            params: ListId::EMPTY,
            body: None,
            spec,
            templ: TemplLink::new(TemplLinkKind::Specialization, i),
        });
        let dep = self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX);
        let depth = std::mem::replace(&mut self.ast.templates.dependent_depth, u32::from(dep));
        let d2 = self.add_pattern(h, kind, Some(ty), payload);
        self.ast.templates.dependent_depth = depth;
        debug_assert_eq!(d, d2);
        self.ast.templates.specs.push(SpecInfo {
            template: tmpl,
            args,
            kind: SpecKind::Undeclared,
            from: tmpl,
            from_args: None,
            point_of_instantiation: Loc::INVALID,
            print_args: args,
            defaulted: 0,
        });
        let _ = self.ast.templates.specializations.insert((tmpl, canonical), d);
        self.ast.templates.spec_order.entry(tmpl).or_default().push(d);
        d
    }

    /// Declares the first written specialization of a function template
    /// in the match slot, preserving its identity for earlier
    /// unevaluated references and the specialization cache.
    pub fn declare_first_function_spec(
        &mut self,
        spec: DeclId,
        lexical: DeclId,
        loc: Loc,
        ty: QualType,
        fspec: crate::decl::FnSpec,
    ) {
        debug_assert_eq!(self.ast.first(spec), spec);
        debug_assert_eq!(self.ast.latest(spec), spec);
        debug_assert!(self.ast.definition(spec).is_none());
        self.ast.decls.set_ty(spec, ty);
        self.ast.decls.respecify_function(spec, fspec);
        self.ast.decls.reset_spec_params(spec);
        let attrs: Vec<_> = self
            .ast
            .lists
            .iter(self.ast.attrs.of_decl(spec))
            .map(|a| {
                let node = *self.ast.attrs.get(a);
                self.ast.attrs.push(crate::attr::AttrNode {
                    flags: node.flags | crate::attr::AttrNode::FROM_SPEC_MATCH,
                    ..node
                })
            })
            .collect();
        if !attrs.is_empty() {
            let list = self.ast.lists.push(&attrs);
            let _ = self.ast.attrs.decl_attrs.refine(spec, list);
        }
        self.declare_spec_in(spec, lexical, loc);
    }

    /// A declaration of function template specialization `spec` written
    /// as an explicit specialization (`template<> int f<int>(int);`,
    /// [temp.expl.spec], sema-templates.md §6.9): a redeclaration of
    /// `spec` with its [`TemplLink::Specialization`] link, function type
    /// `ty` and specifiers `fspec`, located at `loc` and listed in
    /// `lexical` (clang lists the explicit specialization among the decls
    /// of the context it appears in) but entered into no lookup table
    /// (lookup finds the template). Parameters are attached afterwards.
    pub fn function_spec_redecl(
        &mut self,
        spec: DeclId,
        lexical: DeclId,
        loc: Loc,
        ty: QualType,
        fspec: crate::decl::FnSpec,
    ) -> DeclId {
        let n = *self.ast.decls.get(spec);
        let templ = self.ast.decls.function(spec).map_or(TemplLink::NONE, |f| f.templ);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let mut h = DeclHead::new(ctx, n.name(), loc);
        h.misc = n.misc();
        if lexical != ctx {
            h.lexical = Some(lexical);
        }
        let redecl = self.redecl_link(Some(spec));
        let payload = Payload::Function(crate::decl::FunctionData {
            redecl,
            params: ListId::EMPTY,
            body: None,
            spec: fspec,
            templ,
        });
        let dep = self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX);
        let depth = std::mem::replace(&mut self.ast.templates.dependent_depth, u32::from(dep));
        let d = self.add_pattern(h, n.kind(), Some(ty), payload);
        self.ast.templates.dependent_depth = depth;
        if self.ast.decls.member_list(lexical).is_some() {
            self.ast.decls.append_member(lexical, d);
        }
        d
    }

    /// A written explicit instantiation directive (`[extern] template R f<args>(params);`
    /// or `[extern] template R C<args>::f(params);`, `[temp.explicit]`; WP-4738)
    /// targeting function specialization or member function `spec` in lexical context
    /// `lexical` at `loc`: joins `spec`'s redeclaration chain, shares `spec`'s
    /// [`TemplLink`], records `lexical` as its own lexical context without clobbering
    /// any earlier declaration, lists the declaration in `lexical`'s member list, and
    /// marks it as a directive-only redeclaration hidden from `-fdump-ast`.
    pub fn function_inst_redecl(
        &mut self,
        spec: DeclId,
        lexical: DeclId,
        loc: Loc,
        ty: QualType,
        fspec: crate::decl::FnSpec,
    ) -> DeclId {
        let first = self.ast.first(spec);
        let prev = self.ast.latest(first);
        let n = *self.ast.decls.get(first);
        let templ = self.ast.decls.function(first).map_or(TemplLink::NONE, |f| f.templ);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let mut h = DeclHead::new(ctx, n.name(), loc);
        h.misc = n.misc().with_friend(FriendKind::None).with_expl_inst_directive(true);
        if lexical != ctx {
            h.lexical = Some(lexical);
        }
        let redecl = self.redecl_link(Some(prev));
        let payload = Payload::Function(crate::decl::FunctionData {
            redecl,
            params: ListId::EMPTY,
            body: None,
            spec: fspec,
            templ,
        });
        let dep = self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX);
        let depth = std::mem::replace(&mut self.ast.templates.dependent_depth, u32::from(dep));
        let d = self.add_pattern(h, n.kind(), Some(ty), payload);
        self.ast.templates.dependent_depth = depth;
        if self.ast.decls.member_list(lexical).is_some() {
            self.ast.decls.append_member(lexical, d);
        }
        d
    }

    /// The specialization `v<args>` of variable template `template`
    /// ([temp.spec], sema-templates.md §4.7, clang's
    /// `VarTemplateSpecializationDecl`): a `Var` with a
    /// [`TemplLink::Specialization`] link (`SpecKind::Undeclared`) and
    /// declared type `ty`, in the template's semantic context but neither
    /// a member nor a name. `canonical` is `types.canonical_args(args)`;
    /// the caller has probed [`TemplateTables::find_spec`] first.
    pub fn var_spec(
        &mut self,
        template: DeclId,
        args: ArgListId,
        canonical: ArgListId,
        ty: QualType,
        spec: crate::decl::VarSpec,
    ) -> DeclId {
        let tmpl = self.ast.first(template);
        let n = *self.ast.decls.get(tmpl);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let mut h = DeclHead::new(ctx, n.name(), n.loc());
        h.misc = n.misc();
        let i = self.ast.templates.specs.len() as u32;
        let d = self.ast.decls.next_id();
        let redecl = crate::decl::Redecl { prev: None, group: self.ast.redecls.new_group(d) };
        let payload = Payload::Var(crate::decl::VarData {
            redecl,
            init: None,
            spec,
            eval: crate::decl::VarEval::default(),
            templ: TemplLink::new(TemplLinkKind::Specialization, i),
            local_index: crate::decl::VarData::NO_LOCAL_INDEX,
        });
        let dep = self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX);
        let depth = std::mem::replace(&mut self.ast.templates.dependent_depth, u32::from(dep));
        let d2 = self.add_pattern(h, DeclKind::Var, Some(ty), payload);
        self.ast.templates.dependent_depth = depth;
        debug_assert_eq!(d, d2);
        self.ast.templates.specs.push(SpecInfo {
            template: tmpl,
            args,
            kind: SpecKind::Undeclared,
            from: tmpl,
            from_args: None,
            point_of_instantiation: Loc::INVALID,
            print_args: args,
            defaulted: 0,
        });
        let _ = self.ast.templates.specializations.insert((tmpl, canonical), d);
        self.ast.templates.spec_order.entry(tmpl).or_default().push(d);
        d
    }

    /// A redeclaration (or definition) of variable template explicit
    /// specialization `spec` written in lexical context `lexical` at `loc`
    /// with declared type `ty` and specifiers `vspec` ([temp.expl.spec];
    /// WP-3874): joins `spec`'s redeclaration chain, shares `spec`'s
    /// [`TemplLink::Specialization`], is listed in `lexical`'s member list,
    /// and is entered into no lookup table (lookup finds the template).
    pub fn var_spec_redecl(
        &mut self,
        spec: DeclId,
        lexical: DeclId,
        loc: Loc,
        ty: QualType,
        vspec: crate::decl::VarSpec,
    ) -> DeclId {
        self.var_spec_redecl_inner(spec, lexical, loc, ty, vspec, false)
    }

    /// Explicit instantiation directive redeclaration for variable template
    /// specialization or static data member `spec` in `lexical` at `loc`
    /// (`[temp.explicit]`; WP-4738): kept in `members(lexical)` for namespace
    /// views, hidden from `-fdump-ast`, and never a variable definition.
    pub fn var_inst_redecl(
        &mut self,
        spec: DeclId,
        lexical: DeclId,
        loc: Loc,
        ty: QualType,
        vspec: crate::decl::VarSpec,
    ) -> DeclId {
        self.var_spec_redecl_inner(spec, lexical, loc, ty, vspec, true)
    }

    fn var_spec_redecl_inner(
        &mut self,
        spec: DeclId,
        lexical: DeclId,
        loc: Loc,
        ty: QualType,
        vspec: crate::decl::VarSpec,
        directive_only: bool,
    ) -> DeclId {
        let first = self.ast.first(spec);
        let prev = self.ast.latest(first);
        let n = *self.ast.decls.get(first);
        let templ = self.ast.decls.var(first).map_or(TemplLink::NONE, |v| v.templ);
        let ctx = n.ctx().unwrap_or(self.ast.tu);
        let mut h = DeclHead::new(ctx, n.name(), loc);
        h.misc = n.misc().with_friend(FriendKind::None).with_expl_inst_directive(directive_only);
        if lexical != ctx {
            h.lexical = Some(lexical);
        }
        let redecl = self.redecl_link(Some(prev));
        let payload = Payload::Var(crate::decl::VarData {
            redecl,
            init: None,
            spec: vspec,
            eval: crate::decl::VarEval::default(),
            templ,
            local_index: crate::decl::VarData::NO_LOCAL_INDEX,
        });
        let dep = self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX);
        let depth = std::mem::replace(&mut self.ast.templates.dependent_depth, u32::from(dep));
        let d = self.add_pattern(h, DeclKind::Var, Some(ty), payload);
        self.ast.templates.dependent_depth = depth;
        if self.ast.decls.member_list(lexical).is_some() {
            self.ast.decls.append_member(lexical, d);
        }
        d
    }

    /// Gives `redecl`, a redeclaration of `first` that an instantiation
    /// created (the definition of a static data member of a class template
    /// specialization instantiated from the member's out-of-line
    /// definition, [temp.inst]/4, [class.static.data]/3), `first`'s
    /// [`TemplLink`], as the redeclarations
    /// [`AstBuilder::var_spec_redecl`] and [`AstBuilder::var_inst_redecl`]
    /// create share theirs: `member_spec_info(redecl)` then reports the
    /// member's instantiation kind and pattern member, while
    /// [`Ast::instantiated_from`] keeps answering the pattern declaration
    /// recorded for `redecl` in the sparse map (spec/ast.md §4.3, WP-5090).
    /// Nothing happens when `first` has no link or `redecl` already has
    /// one.
    pub fn share_templ_link(&mut self, redecl: DeclId, first: DeclId) {
        let templ = self.ast.templ_link(first);
        if !templ.is_none() && self.ast.templ_link(redecl).is_none() {
            let _ = self.ast.decls.set_templ(redecl, templ);
        }
    }

    /// The variable template partial specialization `template<params> T
    /// v<args>` ([temp.spec.partial], clang's
    /// `VarTemplatePartialSpecializationDecl`): a `Var` named like the
    /// primary `template`, otherwise as [`AstBuilder::class_partial_spec`].
    pub fn var_partial_spec(
        &mut self,
        h: DeclHead,
        template: DeclId,
        params: TemplateParamListId,
        args: ArgListId,
        ty: QualType,
        spec: crate::decl::VarSpec,
    ) -> DeclId {
        let tmpl = self.ast.first(template);
        let canonical = self.ast.types.canonical_args(args);
        let i = self.ast.templates.partials.len() as u32;
        let d = self.ast.decls.next_id();
        let redecl = crate::decl::Redecl { prev: None, group: self.ast.redecls.new_group(d) };
        let payload = Payload::Var(crate::decl::VarData {
            redecl,
            init: None,
            spec,
            eval: crate::decl::VarEval::default(),
            templ: TemplLink::new(TemplLinkKind::PartialSpecialization, i),
            local_index: crate::decl::VarData::NO_LOCAL_INDEX,
        });
        self.add_partial(h, tmpl, params, args, canonical, DeclKind::Var, ty, payload, None)
    }

    /// Redeclares variable template partial specialization `prev` (row
    /// `prev_index`) with its own template-head `params`, converted
    /// arguments `args`, type `ty`, and specifiers `spec` (WP-3740),
    /// otherwise as [`AstBuilder::class_partial_spec_redecl`].
    #[allow(clippy::too_many_arguments)]
    pub fn var_partial_spec_redecl(
        &mut self,
        h: DeclHead,
        template: DeclId,
        params: TemplateParamListId,
        args: ArgListId,
        ty: QualType,
        spec: crate::decl::VarSpec,
        prev: DeclId,
        prev_index: u32,
    ) -> DeclId {
        let tmpl = self.ast.first(template);
        let canonical = self.ast.types.canonical_args(args);
        let i = self.ast.templates.partials.len() as u32;
        let redecl = self.redecl_link(Some(prev));
        let payload = Payload::Var(crate::decl::VarData {
            redecl,
            init: None,
            spec,
            eval: crate::decl::VarEval::default(),
            templ: TemplLink::new(TemplLinkKind::PartialSpecialization, i),
            local_index: crate::decl::VarData::NO_LOCAL_INDEX,
        });
        self.add_partial(
            h,
            tmpl,
            params,
            args,
            canonical,
            DeclKind::Var,
            ty,
            payload,
            Some(prev_index),
        )
    }

    /// Appends implicit variable template specialization `spec`,
    /// instantiated from `pattern` (the primary's variable or a partial
    /// specialization), to the member list of the pattern's lexical
    /// context: clang lists it there, after the decls present when it is
    /// first referenced (spec/ast-dump.md §5), and locates it at the
    /// pattern.
    pub fn list_implicit_spec(&mut self, spec: DeclId, pattern: DeclId) {
        let p = *self.ast.decls.get(pattern);
        self.ast.decls.set_loc(spec, p.loc());
        let ctx = self.ast.decls.get(spec).ctx().unwrap_or(self.ast.tu);
        let lexical = self.ast.decls.lexical_ctx(pattern).unwrap_or(ctx);
        // The primary's variable sits in its `VarTemplateDecl`.
        let lexical = if self.ast.decls.get(lexical).kind() == DeclKind::VarTemplate {
            self.ast.decls.lexical_ctx(lexical).unwrap_or(ctx)
        } else {
            lexical
        };
        if lexical != ctx {
            let _ = self.ast.decls.set_lexical_ctx(spec, lexical);
        }
        if self.ast.decls.member_list(lexical).is_some() {
            self.ast.decls.append_member(lexical, spec);
        }
        self.ast.decls.bump_decl_gen();
    }

    /// Locates specialization `spec` at `loc`, the template-name of the
    /// explicit instantiation that first makes it explicit, before that
    /// instantiation runs (clang `ActOnExplicitInstantiation` updates the
    /// location first, so diagnostics during the instantiation that point
    /// at the class point there).
    pub fn relocate_spec(&mut self, spec: DeclId, loc: Loc) {
        self.ast.decls.set_loc(spec, loc);
    }

    /// Locates function `f`, whose definition is being instantiated from
    /// pattern definition `def`, at `def` (clang
    /// `InstantiateFunctionDefinition` copies the pattern definition's
    /// location and declarator end): diagnostics in the instantiated
    /// definition that point at the function, and later notes about it,
    /// name the out-of-line definition rather than the in-class
    /// declaration (spec/sema-templates.md §4.4).
    pub fn relocate_to_pattern_definition(&mut self, f: DeclId, def: DeclId) {
        let loc = self.ast.decls.get(def).loc();
        if self.ast.decls.get(f).loc() == loc {
            return;
        }
        self.ast.decls.set_loc(f, loc);
        if let Some(&end) = self.ast.decls.cold.declarator_end.get(def) {
            let _ = self.ast.decls.cold.declarator_end.insert(f, end);
        }
    }

    /// Marks specialization `spec` as declared in lexical context
    /// `lexical` (an explicit specialization or instantiation, which
    /// clang lists among the decls of the context it appears in;
    /// spec/ast-dump.md §5). Called once per specialization, when it
    /// first becomes explicit (from `Undeclared` or
    /// `ImplicitInstantiation`); implicit specializations are in no member
    /// list. The specialization is then located at `loc` (its name in the
    /// explicit declaration).
    pub fn declare_spec_in(&mut self, spec: DeclId, lexical: DeclId, loc: Loc) {
        self.ast.decls.set_loc(spec, loc);
        let ctx = self.ast.decls.get(spec).ctx().unwrap_or(self.ast.tu);
        if lexical != ctx && !self.ast.decls.get(spec).has(DeclFlags::HAS_LEXICAL_CTX) {
            let _ = self.ast.decls.set_lexical_ctx(spec, lexical);
        }
        if self.ast.decls.member_list(lexical).is_some() {
            self.ast.decls.append_member(lexical, spec);
        }
        self.ast.decls.bump_decl_gen();
    }

    /// Links `member`, a member of a class template specialization, to the
    /// pattern member `pattern` it was instantiated from
    /// ([`TemplLink::MemberOfSpecialization`]); records it in the member
    /// map of `spec`. Members of kinds without a [`TemplLink`] go to the
    /// sparse `instantiated_from` map instead.
    pub fn member_of_spec(&mut self, spec: DeclId, member: DeclId, pattern: DeclId) {
        use crate::decl::PayloadClass;
        self.ast.templates.record_member(spec, pattern, member);
        let templatable = matches!(
            self.ast.decls.get(member).kind().payload(),
            PayloadClass::Function | PayloadClass::Var | PayloadClass::Record | PayloadClass::Enum
        );
        if templatable {
            let i = self.ast.templates.member_specs.len() as u32;
            if self
                .ast
                .decls
                .set_templ(member, TemplLink::new(TemplLinkKind::MemberOfSpecialization, i))
                .is_ok()
            {
                self.ast.templates.member_specs.push(MemberSpecInfo {
                    instantiated_from: pattern,
                    kind: SpecKind::ImplicitInstantiation,
                    point_of_instantiation: Loc::INVALID,
                });
                return;
            }
        }
        self.ast.templates.set_instantiated_from(member, pattern);
    }

    // -------------------------------------------------------------------
    // dependent expressions (spec/sema-templates.md §2.4)
    // -------------------------------------------------------------------

    #[allow(clippy::unused_self, reason = "one place to change the dependent type's identity")]
    fn dependent_ty(&self) -> QualType {
        QualType::DEPENDENT
    }

    fn side(&mut self, e: ExprId, nns: Option<NnsId>, targs: Option<ArgListId>) {
        if let Some(n) = nns {
            let _ = self.ast.templates.expr_nns.insert(e, n);
        }
        if let Some(t) = targs {
            let _ = self.ast.templates.expr_targs.insert(e, t);
        }
    }

    fn targs_deps(&self, targs: Option<ArgListId>) -> ExprDeps {
        let mut d = ExprDeps::NONE;
        if let Some(l) = targs {
            for &a in self.ast.types.args(l) {
                d |= arg_deps(self, a);
            }
        }
        d
    }

    /// The `RequiresExprBody` of a requires-expression in context `ctx`
    /// ([expr.prim.req]/5): the parameters' declaration context.
    pub fn requires_body(&mut self, ctx: DeclId, loc: Loc) -> DeclId {
        let payload = Payload::Scope(ScopeData { members: Members::default(), aux: 0 });
        // Not a member of `ctx` (clang never lists it among its decls).
        let h = DeclHead::new(ctx, DeclName::EMPTY, loc);
        self.add_unregistered(h, DeclKind::RequiresExprBody, payload, false)
    }

    /// A template argument for expression `e`: dependent expressions get
    /// their canonical profile (spec/types.md §7.2), so equivalent
    /// arguments ([temp.over.link]/5) canonicalize alike.
    pub fn template_arg_expr(&mut self, e: ExprId) -> TemplateArg {
        if self.deps(e).is_none() {
            return TemplateArg::expr(e, None);
        }
        let p = self.ast.profile_expr(e);
        TemplateArg::expr(e, Some(p))
    }

    /// A template argument for `e` whose converted value designates a
    /// templated entity: value-dependent because each specialization of
    /// its enclosing template has its own entity ([temp.dep.temp]/3).
    pub fn template_arg_by_address(&mut self, e: ExprId) -> TemplateArg {
        if !self.deps(e).contains(ExprDeps::VALUE) {
            self.ast.exprs.mark_value_dependent(e);
        }
        self.template_arg_expr(e)
    }

    /// `T::name` / `X<T>::name<args>` / `X<T>::operator()` in an
    /// expression ([temp.dep.expr]/3): `DependentScopeDeclRefExpr`, a
    /// type-dependent lvalue (`b` holds the [`DeclName`]).
    pub fn dependent_scope_decl_ref(
        &mut self,
        nns: NnsId,
        name: DeclName,
        targs: Option<ArgListId>,
        begin: Loc,
        loc: Loc,
    ) -> ExprId {
        let ty = self.dependent_ty();
        let deps = DEP_ALL | self.targs_deps(targs) | nns_deps(self, Some(nns));
        let e = self.simple(
            ExprKind::DependentScopeDeclRefExpr,
            ValueCategory::LValue,
            deps,
            0,
            ty,
            loc,
            nns.raw(),
            name.to_raw(),
        );
        self.side(e, None, targs);
        if begin != loc {
            let _ = self.ast.templates.expr_begin.insert(e, begin);
        }
        e
    }

    /// An unresolved function name `f` (for a dependent call or a
    /// function template-id): `UnresolvedLookupExpr` of overloaded
    /// function type naming `decls`; `adl` when argument-dependent lookup
    /// applies at instantiation ([temp.dep.candidate]).
    pub fn unresolved_lookup(
        &mut self,
        name: DeclName,
        decls: &[DeclId],
        adl: bool,
        nns: Option<NnsId>,
        targs: Option<ArgListId>,
        loc: Loc,
    ) -> ExprId {
        self.unresolved_lookup_in(name, decls, adl, nns, targs, false, loc)
    }

    /// [`Self::unresolved_lookup`]; `dependent` for a name that is
    /// type-dependent itself (a member template of the current
    /// instantiation, [temp.dep.expr]/3).
    #[allow(clippy::too_many_arguments, reason = "the lookup fields")]
    pub fn unresolved_lookup_in(
        &mut self,
        name: DeclName,
        decls: &[DeclId],
        adl: bool,
        nns: Option<NnsId>,
        targs: Option<ArgListId>,
        dependent: bool,
        loc: Loc,
    ) -> ExprId {
        let list = self.ast.lists.push(decls);
        let deps = self.targs_deps(targs) | if dependent { DEP_ALL } else { ExprDeps::NONE };
        let deps = if deps.intersects(ExprDeps::VALUE) { deps | DEP_ALL } else { deps };
        let deps = deps | nns_deps(self, nns);
        // clang's `OverloadExpr`: a type-dependent name (dependent explicit
        // arguments) has the dependent type.
        let ty =
            if deps.contains(ExprDeps::TYPE) { self.dependent_ty() } else { QualType::OVERLOAD };
        let e = self.simple(
            ExprKind::UnresolvedLookupExpr,
            ValueCategory::LValue,
            deps,
            u8::from(adl),
            ty,
            loc,
            name.to_raw(),
            list.raw(),
        );
        self.side(e, nns, targs);
        e
    }

    /// `base.name` / `base->name` with a type-dependent object
    /// ([temp.dep.expr]/5): `CXXDependentScopeMemberExpr`.
    #[allow(clippy::too_many_arguments, reason = "the member-access fields")]
    pub fn dependent_member(
        &mut self,
        base: Option<ExprId>,
        arrow: bool,
        name: DeclName,
        template_kw: bool,
        nns: Option<NnsId>,
        targs: Option<ArgListId>,
        loc: Loc,
    ) -> ExprId {
        let ty = self.dependent_ty();
        let deps = DEP_ALL
            | base.map_or(ExprDeps::NONE, |b| self.deps(b))
            | self.targs_deps(targs)
            | nns_deps(self, nns);
        let aux = u8::from(arrow) | (u8::from(template_kw) << 1);
        let e = self.simple(
            ExprKind::CXXDependentScopeMemberExpr,
            ValueCategory::LValue,
            deps,
            aux,
            ty,
            loc,
            ExprId::raw_opt(base),
            name.to_raw(),
        );
        self.side(e, nns, targs);
        e
    }

    /// `T(args)` / `T{args}` with a dependent `T` or a type-dependent
    /// argument ([expr.type.conv]): `CXXUnresolvedConstructExpr`; `list`
    /// for the braced form, `open` is the opening `(` or `{`, `rparen`
    /// is the closing `)` or `}`. It is type-dependent only when `T` is
    /// ([temp.dep.expr]/3: `int(t)` has type `int`); a type-dependent
    /// argument makes it value-dependent (clang `computeDependence`).
    pub fn unresolved_construct(
        &mut self,
        ty: QualType,
        args: &[ExprId],
        list: bool,
        loc: Loc,
        open: Loc,
        rparen: Loc,
    ) -> ExprId {
        // [temp.dep.expr]/3: with a placeholder for a deduced type
        // (`auto(x)`, CTAD `W(x)`), a type-dependent argument makes the
        // whole expression type-dependent; otherwise only value-dependent.
        use crate::types::TypeView;
        let placeholder = matches!(
            self.ast.types.view(ty.ty()),
            TypeView::Auto { deduced: None, .. }
                | TypeView::DeducedTemplateSpecialization { deduced: None, .. }
        );
        let mut deps = self.type_deps(ty);
        for &a in args {
            let d = self.deps(a);
            if placeholder {
                deps |= d;
            } else if d.contains(ExprDeps::TYPE) {
                deps |= ExprDeps::VALUE_INST;
            }
            deps |= d.without(ExprDeps::TYPE);
        }
        let vk = self.ref_category(ty);
        // A glvalue of the referenced type (clang `getNonLValueExprType`);
        // the type as written is kept for substitution, mangling and
        // printing ([`crate::expr::Exprs::unresolved_construct_type`]).
        let node_ty = if self.ast.types.is_reference(ty) {
            self.ast.types.pointee(ty).unwrap_or(ty)
        } else {
            ty
        };
        let l = self.ast.lists.push(args);
        let e = self.simple(
            ExprKind::CXXUnresolvedConstructExpr,
            vk,
            deps,
            u8::from(list),
            node_ty,
            loc,
            l.raw(),
            0,
        );
        if node_ty != ty {
            let _ = self.ast.exprs.cold.cast_written.insert(e, ty);
        }
        if open.is_valid() {
            let _ = self.ast.exprs.cold.trait_rhs_loc.insert(e, open);
        }
        let _ = self.ast.exprs.cold.end_loc.insert(e, rparen);
        e
    }

    fn ref_category(&self, ty: QualType) -> ValueCategory {
        use crate::types::TypeView;
        // Through sugar: `R(x)` with `typedef int& R`.
        match self.ast.types.view(self.ast.types.canonical(ty).ty()) {
            TypeView::LValueRef(_) => ValueCategory::LValue,
            TypeView::RValueRef(_) => ValueCategory::XValue,
            _ => ValueCategory::PRValue,
        }
    }

    /// A built-in unary operator on a type-dependent operand
    /// ([temp.dep.expr]/1, resolved at instantiation): `<dependent type>`,
    /// an lvalue for `*` and prefix `++`/`--` (clang's `CreateOverloadedUnaryOp`
    /// with no visible operator functions), else a prvalue.
    pub fn dependent_unary(&mut self, op: UnaryOp, operand: ExprId, loc: Loc) -> ExprId {
        let vk = if matches!(op, UnaryOp::PreInc | UnaryOp::PreDec | UnaryOp::Deref) {
            ValueCategory::LValue
        } else {
            ValueCategory::PRValue
        };
        let deps = self.deps(operand) | DEP_ALL;
        self.push_expr(
            ExprKind::UnaryOperator,
            vk,
            ObjectKind::Ordinary,
            ExprFlags::CANNOT_OVERFLOW,
            deps,
            op as u8,
            self.dependent_ty(),
            loc,
            operand.raw(),
            0,
        )
    }

    /// A built-in binary operator with a type-dependent operand
    /// ([temp.dep.expr]/1): a `<dependent type>` prvalue, or for a
    /// compound assignment an lvalue whose computation types are
    /// dependent too.
    pub fn dependent_binary(&mut self, op: BinaryOp, lhs: ExprId, rhs: ExprId, loc: Loc) -> ExprId {
        let ty = self.dependent_ty();
        if op.is_compound_assignment() {
            return self.compound_assign(op, lhs, rhs, ty, ty, ty, loc);
        }
        let deps = self.deps(lhs) | self.deps(rhs) | DEP_ALL;
        self.simple(
            ExprKind::BinaryOperator,
            ValueCategory::PRValue,
            deps,
            op as u8,
            ty,
            loc,
            lhs.raw(),
            rhs.raw(),
        )
    }

    /// `c ? t : e` with a type-dependent arm ([temp.dep.expr]/1): a
    /// `<dependent type>` prvalue.
    pub fn dependent_conditional(
        &mut self,
        cond: ExprId,
        then: ExprId,
        els: ExprId,
        loc: Loc,
    ) -> ExprId {
        let deps = self.deps(cond) | self.deps(then) | self.deps(els) | DEP_ALL;
        let side = self.ast.exprs.push_cond_arms(then, els);
        let ty = self.dependent_ty();
        self.simple(
            ExprKind::ConditionalOperator,
            ValueCategory::PRValue,
            deps,
            0,
            ty,
            loc,
            cond.raw(),
            side,
        )
    }

    /// `( exprs )` kept unresolved as a dependent initializer
    /// ([dcl.init.general]/16 is applied at instantiation): `ParenListExpr`.
    pub fn paren_list(&mut self, exprs: &[ExprId], l: Loc, r: Loc) -> ExprId {
        let mut deps = ExprDeps::NONE;
        for &a in exprs {
            deps |= self.deps(a);
        }
        let ty = self.dependent_ty();
        let list = self.ast.lists.push(exprs);
        let e = self.simple(
            ExprKind::ParenListExpr,
            ValueCategory::PRValue,
            deps,
            0,
            ty,
            l,
            list.raw(),
            0,
        );
        let _ = self.ast.exprs.cold.end_loc.insert(e, r);
        e
    }

    /// `sizeof...(pack)` ([expr.sizeof]/5): `SizeOfPackExpr`, a
    /// value-dependent prvalue of type `size_t`.
    pub fn size_of_pack(
        &mut self,
        pack: DeclId,
        size_t: QualType,
        loc: Loc,
        rparen: Loc,
    ) -> ExprId {
        let e = self.simple(
            ExprKind::SizeOfPackExpr,
            ValueCategory::PRValue,
            ExprDeps::VALUE_INST,
            0,
            size_t,
            loc,
            pack.raw(),
            0,
        );
        let _ = self.ast.exprs.cold.end_loc.insert(e, rparen);
        e
    }

    /// `pattern...` ([temp.variadic]/5): `PackExpansionExpr` with the
    /// pattern's category; the expansion has no unexpanded packs of its
    /// own. Its type is the dependent type, or the pattern's type when
    /// `pattern_type` is set (clang 22 keeps it: `PackExpansionExpr 'Ts'`).
    pub fn pack_expansion_expr(
        &mut self,
        pattern: ExprId,
        ellipsis: Loc,
        pattern_type: bool,
    ) -> ExprId {
        let deps = (self.deps(pattern) | DEP_ALL).without(ExprDeps::UNEXPANDED_PACK);
        let n = *self.ast.exprs.get(pattern);
        let vk = n.value_category();
        let ty = if pattern_type { n.ty() } else { self.dependent_ty() };
        self.simple(ExprKind::PackExpansionExpr, vk, deps, 0, ty, ellipsis, pattern.raw(), 0)
    }

    /// `pack...[index]` (C++26 [expr.prim.pack.index]): `PackIndexingExpr`
    /// of dependent type, located at the pack's name and ending at `]`.
    /// The pack is expanded by the indexing; packs in `index` stay.
    pub fn pack_indexing_expr(&mut self, pattern: ExprId, index: ExprId, rsquare: Loc) -> ExprId {
        let deps =
            ((self.deps(pattern) | DEP_ALL).without(ExprDeps::UNEXPANDED_PACK)) | self.deps(index);
        let n = *self.ast.exprs.get(pattern);
        let ty = self.dependent_ty();
        let e = self.simple(
            ExprKind::PackIndexingExpr,
            ValueCategory::LValue,
            deps,
            0,
            ty,
            n.loc(),
            pattern.raw(),
            index.raw(),
        );
        let _ = self.ast.exprs.cold.end_loc.insert(e, rsquare);
        e
    }

    /// A fold-expression ([expr.prim.fold]): `CXXFoldExpr`, a dependent
    /// prvalue. `lhs`/`rhs` are the operands as written (`( ... op e )` has
    /// no `lhs`, `( e op ... )` no `rhs`).
    pub fn fold_expr(
        &mut self,
        lhs: Option<ExprId>,
        op: BinaryOp,
        rhs: Option<ExprId>,
        lparen: Loc,
        rparen: Loc,
    ) -> ExprId {
        let mut deps = DEP_ALL;
        for e in [lhs, rhs].into_iter().flatten() {
            deps |= self.deps(e);
        }
        let deps = deps.without(ExprDeps::UNEXPANDED_PACK);
        let ty = self.dependent_ty();
        let e = self.simple(
            ExprKind::CXXFoldExpr,
            ValueCategory::PRValue,
            deps,
            op as u8,
            ty,
            lparen,
            ExprId::raw_opt(lhs),
            ExprId::raw_opt(rhs),
        );
        let _ = self.ast.exprs.cold.end_loc.insert(e, rparen);
        e
    }

    /// A requires-expression record (body `body`, its parameters and
    /// requirements); its index, a `RequiresExpr`'s `b`. The declaration
    /// image builds the record of an imported expression with it.
    pub fn requires_record(
        &mut self,
        body: DeclId,
        params: &[DeclId],
        reqs: &[Requirement],
    ) -> u32 {
        let t = &mut self.ast.templates;
        let first = t.requirements.len() as u32;
        t.requirements.extend_from_slice(reqs);
        let params = self.ast.lists.push(params);
        let t = &mut self.ast.templates;
        let i = t.requires.len() as u32;
        t.requires.push(RequiresData { body, params, first, len: reqs.len() as u32 });
        i
    }

    /// A requires-expression ([expr.prim.req]): a `bool` prvalue,
    /// value-dependent when a requirement is.
    pub fn requires_expr(
        &mut self,
        body: DeclId,
        params: &[DeclId],
        reqs: &[Requirement],
        bool_ty: QualType,
        loc: Loc,
        rbrace: Loc,
    ) -> ExprId {
        // [temp.variadic]/5: the expression contains an unexpanded pack
        // when its parameter-declaration-clause or a requirement does
        // (`requires(const Ts& t) { t < t; }`); a local parameter pack
        // (`const Ts&... t`) has an expansion type and expands its own.
        let mut dep = false;
        let mut unexpanded = false;
        for &p in params {
            if let Some(t) = self.ast.decls.get(p).ty() {
                let d = self.type_deps(t);
                dep |= !d.is_none();
                unexpanded |= d.contains(ExprDeps::UNEXPANDED_PACK);
            }
        }
        for r in reqs {
            let d = match *r {
                Requirement::Simple(e) | Requirement::Nested(e) => self.deps(e),
                // The type-constraint's own arguments (`-> C<T>`) count;
                // its invented first parameter does not (WP-1471).
                Requirement::Compound { expr, constraint, .. } => {
                    let mut d = self.deps(expr);
                    if let Some(c) = constraint
                        && self.ast.exprs.get(c).kind() == ExprKind::ConceptSpecializationExpr
                        && let Some(l) = ArgListId::from_raw(self.ast.exprs.get(c).b())
                    {
                        for &a in self.ast.types.args(l).iter().skip(1) {
                            d |= arg_deps(self, a);
                        }
                    }
                    d
                }
                Requirement::Type(t, _) => self.type_deps(t),
            };
            dep |= !d.is_none();
            unexpanded |= d.contains(ExprDeps::UNEXPANDED_PACK);
        }
        let i = self.requires_record(body, params, reqs);
        let mut deps = if dep { ExprDeps::VALUE_INST } else { ExprDeps::NONE };
        if unexpanded {
            deps |= ExprDeps::UNEXPANDED_PACK;
        }
        let e = self.simple(
            ExprKind::RequiresExpr,
            ValueCategory::PRValue,
            deps,
            0,
            bool_ty,
            loc,
            body.raw(),
            i,
        );
        let _ = self.ast.exprs.cold.end_loc.insert(e, rbrace);
        e
    }

    /// A substituted non-type template parameter reference
    /// ([temp.inst]; clang's `SubstNonTypeTemplateParmExpr`): `param` is
    /// the `NonTypeTemplateParmDecl` the pattern named and `replacement`
    /// the converted argument expression. It has the replacement's
    /// category and type and none of the pattern's dependence.
    pub fn subst_nttp_expr(&mut self, param: DeclId, replacement: ExprId, loc: Loc) -> ExprId {
        self.subst_nttp_expr_flagged(param, replacement, loc, ExprFlags::NONE)
    }

    /// [`Self::subst_nttp_expr`] with `flags`
    /// ([`ExprFlags::REFERENCE_PARAMETER`]).
    pub fn subst_nttp_expr_flagged(
        &mut self,
        param: DeclId,
        replacement: ExprId,
        loc: Loc,
        flags: ExprFlags,
    ) -> ExprId {
        let n = *self.ast.exprs.get(replacement);
        self.push_expr(
            ExprKind::SubstNonTypeTemplateParmExpr,
            n.value_category(),
            n.object_kind(),
            flags,
            n.deps(),
            0,
            n.ty(),
            loc,
            param.raw(),
            replacement.raw(),
        )
    }

    /// A non-type template parameter pack substituted while its
    /// expansion is still dependent on a retained level ([temp.variadic]/5;
    /// clang's `SubstNonTypeTemplateParmPackExpr`, spec/sema-templates.md
    /// §7.2): `param` is the pack and `args` its argument pack. A prvalue
    /// of `ty`, value-dependent and naming an unexpanded pack, so an
    /// enclosing expansion selects its element per index.
    pub fn subst_nttp_pack_expr(
        &mut self,
        param: DeclId,
        args: ArgListId,
        ty: QualType,
        loc: Loc,
    ) -> ExprId {
        self.simple(
            ExprKind::SubstNonTypeTemplateParmPackExpr,
            ValueCategory::PRValue,
            ExprDeps::VALUE_INST.with(ExprDeps::UNEXPANDED_PACK),
            0,
            ty,
            loc,
            param.raw(),
            args.raw(),
        )
    }

    /// A reference to an instantiated function parameter pack whose
    /// expansion is still dependent on a retained level ([temp.variadic]/5;
    /// clang's `FunctionParmPackExpr`, spec/sema-templates.md §7.2):
    /// `param` is the pattern's pack and `params` the list of the
    /// `ParmVar`s it expanded to. An lvalue of the dependent `ty`, naming
    /// an unexpanded pack, so an enclosing expansion selects its element
    /// per index.
    pub fn function_parm_pack_expr(
        &mut self,
        param: DeclId,
        params: ListId,
        ty: QualType,
        loc: Loc,
    ) -> ExprId {
        self.simple(
            ExprKind::FunctionParmPackExpr,
            ValueCategory::LValue,
            ExprDeps::TYPE_VALUE_INST.with(ExprDeps::UNEXPANDED_PACK),
            0,
            ty,
            loc,
            param.raw(),
            params.raw(),
        )
    }

    /// `P<args>` naming concept or variable template template parameter
    /// `p` (P2841R7 [temp.names]): a value-dependent
    /// `ConceptSpecializationExpr` naming `p` (a `bool` prvalue,
    /// [temp.dep.constexpr]/2), or a type-dependent
    /// `UnresolvedLookupExpr` whose one declaration is `p`. Either names
    /// an unexpanded pack when `p` is a pack. Substitution forms the
    /// template-id of `p`'s argument.
    pub fn ttp_template_id_expr(
        &mut self,
        p: DeclId,
        concept: bool,
        args: ArgListId,
        bool_ty: QualType,
        loc: Loc,
    ) -> ExprId {
        let pack = self.ast.template_parm(p).is_some_and(|x| x.pack);
        let mut deps = self.targs_deps(Some(args)) | DEP_ALL;
        if concept {
            deps = deps.without(ExprDeps::TYPE);
        }
        if pack {
            deps |= ExprDeps::UNEXPANDED_PACK;
        }
        if concept {
            return self.push_expr(
                ExprKind::ConceptSpecializationExpr,
                ValueCategory::PRValue,
                ObjectKind::Ordinary,
                ExprFlags::NONE,
                deps,
                0,
                bool_ty,
                loc,
                p.raw(),
                args.raw(),
            );
        }
        let name = self.ast.decls.get(p).name();
        let list = self.ast.lists.push(&[p]);
        let ty = self.dependent_ty();
        let e = self.simple(
            ExprKind::UnresolvedLookupExpr,
            ValueCategory::LValue,
            deps,
            0,
            ty,
            loc,
            name.to_raw(),
            list.raw(),
        );
        self.side(e, None, Some(args));
        e
    }

    /// `C<args>` naming concept `c` ([temp.names]/8): a
    /// `ConceptSpecializationExpr`, a `bool` prvalue, value-dependent when
    /// an argument is dependent.
    pub fn concept_spec_expr(
        &mut self,
        c: DeclId,
        args: ArgListId,
        bool_ty: QualType,
        loc: Loc,
    ) -> ExprId {
        // Value-dependent only when an argument is type- or value-dependent;
        // a merely instantiation-dependent argument (`C<TC<N>>`, `N` a
        // constant local of a function template) leaves it instantiation-
        // dependent, like clang's `ConceptSpecializationExpr` dependence.
        // A concept template parameter's concept-id is value-dependent.
        if self.ast.decls.get(c).kind() == DeclKind::TemplateTemplateParm {
            return self.ttp_template_id_expr(c, true, args, bool_ty, loc);
        }
        let d = self.targs_deps(Some(args));
        let mut deps = d.without(ExprDeps::TYPE_VALUE_INST);
        if d.intersects(ExprDeps::TYPE.with(ExprDeps::VALUE)) {
            deps |= ExprDeps::VALUE_INST;
        } else if d.intersects(ExprDeps::INSTANTIATION) {
            deps |= ExprDeps::INSTANTIATION;
        }
        self.push_expr(
            ExprKind::ConceptSpecializationExpr,
            ValueCategory::PRValue,
            ObjectKind::Ordinary,
            ExprFlags::NONE,
            deps,
            0,
            bool_ty,
            loc,
            c.raw(),
            args.raw(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_functions_follow_the_final_checks() {
        let mut tables = TemplateTables::default();
        let (leaf, caller) = (DeclId::new(1), DeclId::new(2));
        assert!(tables.skipped_for(caller).is_none());
        let check = SkippedCheck {
            at: Loc::from_raw(4),
            request: Loc::from_raw(7),
            ty: "'B'".into(),
            referrers: vec![caller],
        };
        tables.set_skipped_checks([(leaf, check)].into_iter().collect());
        for d in [leaf, caller] {
            assert_eq!(tables.skipped_for(d).unwrap().0, leaf);
        }
        tables.set_skipped_checks(FxHashMap::default());
        assert!(tables.skipped_for(caller).is_none());
        assert!(tables.skipped_for(leaf).is_none());
    }

    #[test]
    fn spec_written_args_partial_eq_compares_slice_contents() {
        let entry = (Loc::from_raw(7), ArgListId::new(3));
        let borrowed = SpecWrittenArgs::Borrowed(core::slice::from_ref(&entry));
        let one = SpecWrittenArgs::One([entry]);
        let owned = SpecWrittenArgs::Owned(vec![entry]);
        assert_eq!(borrowed, one);
        assert_eq!(one, owned);
        assert_eq!(borrowed, owned);

        let empty_borrowed = SpecWrittenArgs::Borrowed(&[]);
        let empty_owned = SpecWrittenArgs::Owned(Vec::new());
        assert_eq!(empty_borrowed, empty_owned);
        assert_ne!(empty_borrowed, one);
    }

    #[test]
    fn unresolved_var_template_totality_and_rule() {
        use std::sync::Arc;

        use kiln_source::symbol::Interner;

        use crate::builder::DeclHead;
        use crate::decl::{DeclKind, FnSpec, VarSpec};
        use crate::expr::{ExprFlags, NonOdrUse};
        use crate::types::{ExcSpec, FuncInfo, TargetTypes, TypeContext};

        let interner = Arc::new(Interner::new());
        let (v_sym, f_sym, p_sym) =
            (interner.intern("V"), interner.intern("F"), interner.intern("plain"));
        let mut ast = Ast::new(interner, TypeContext::new(TargetTypes::default()));
        let tu = ast.tu;
        let loc = Loc::from_raw(10);
        let params = ast.builder().template_param_list(loc, loc, loc, 0, &[], None);

        let plain_var = ast.builder().var(
            DeclHead::new(tu, DeclName::ident(p_sym), loc),
            QualType::BOOL,
            VarSpec::new(),
            None,
        );
        let lit = ast.builder().bool_literal(QualType::BOOL, true, loc);
        let dre = ast.builder().decl_ref(
            plain_var,
            QualType::BOOL,
            loc,
            None,
            NonOdrUse::None,
            ExprFlags::NONE,
        );
        assert_eq!(ast.unresolved_var_template(lit), None);
        assert_eq!(ast.unresolved_var_template_with_shadow(lit), None);
        assert_eq!(ast.unresolved_var_template(dre), None);

        let mut mk_vt = |prev_var, prev_tmpl| {
            let pat = ast.builder().var(
                DeclHead::new(tu, DeclName::ident(v_sym), loc),
                QualType::BOOL,
                VarSpec::new(),
                prev_var,
            );
            (pat, ast.builder().template_decl(DeclKind::VarTemplate, pat, params, prev_tmpl))
        };
        let (v_pat1, vt1) = mk_vt(None, None);
        let (_, vt2) = mk_vt(Some(v_pat1), Some(vt1));
        let (_, vt_other) = mk_vt(None, None);

        let fn_ty = ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
        let fn_pat = ast.builder().function(
            DeclHead::new(tu, DeclName::ident(f_sym), loc),
            DeclKind::Function,
            fn_ty,
            FnSpec::new(),
            None,
        );
        let ft = ast.builder().template_decl(DeclKind::FunctionTemplate, fn_pat, params, None);
        let shadow =
            ast.builder().using_shadow(DeclHead::new(tu, DeclName::ident(v_sym), loc), vt2, None);

        let mut mk_ule = |sym, decls: &[DeclId]| {
            ast.builder().unresolved_lookup(DeclName::ident(sym), decls, false, None, None, loc)
        };
        let ule_empty = mk_ule(v_sym, &[]);
        let ule_var = mk_ule(p_sym, &[plain_var]);
        let ule_fn = mk_ule(f_sym, &[ft]);
        let ule_ambig = mk_ule(v_sym, &[vt1, vt_other]);
        let ule_redecl = mk_ule(v_sym, &[vt2]);
        let ule_found_shadow = mk_ule(v_sym, &[vt2]);
        let ule_direct_shadow = mk_ule(v_sym, &[shadow]);
        assert!(ast.note_unresolved_found(ule_found_shadow, &[shadow]));

        assert_eq!(ast.unresolved_var_template(ule_empty), None);
        assert_eq!(ast.unresolved_var_template(ule_var), None);
        assert_eq!(ast.unresolved_var_template(ule_fn), None);
        assert_eq!(ast.unresolved_var_template(ule_ambig), None);
        assert_eq!(ast.unresolved_var_template(ule_redecl), Some(vt1));
        assert_eq!(ast.unresolved_var_template_with_shadow(ule_redecl), Some((vt1, None)));
        assert_eq!(ast.unresolved_var_template(ule_found_shadow), Some(vt1));
        assert_eq!(
            ast.unresolved_var_template_with_shadow(ule_found_shadow),
            Some((vt1, Some(shadow)))
        );
        assert_eq!(ast.unresolved_var_template(ule_direct_shadow), Some(vt1));
        assert_eq!(
            ast.unresolved_var_template_with_shadow(ule_direct_shadow),
            Some((vt1, Some(shadow)))
        );
    }

    #[test]
    fn dependent_member_found_query_totality_and_first_write_wins() {
        use std::sync::Arc;

        use kiln_source::symbol::Interner;

        use crate::builder::DeclHead;
        use crate::decl::{DeclKind, FnSpec};
        use crate::types::{ExcSpec, FuncInfo, TargetTypes, TypeContext};

        let interner = Arc::new(Interner::new());
        let (f_sym, g_sym) = (interner.intern("f"), interner.intern("g"));
        let mut ast = Ast::new(interner, TypeContext::new(TargetTypes::default()));
        let tu = ast.tu;
        let loc = Loc::from_raw(10);
        let fn_ty = ast.types.function(QualType::VOID, &[], FuncInfo::default(), ExcSpec::None);
        let d1 = ast.builder().function(
            DeclHead::new(tu, DeclName::ident(f_sym), loc),
            DeclKind::Function,
            fn_ty,
            FnSpec::new(),
            None,
        );
        let d2 = ast.builder().function(
            DeclHead::new(tu, DeclName::ident(g_sym), loc),
            DeclKind::Function,
            fn_ty,
            FnSpec::new(),
            None,
        );
        let lit = ast.builder().bool_literal(QualType::BOOL, true, loc);
        let dm = ast.builder().dependent_member(
            None,
            true,
            DeclName::ident(f_sym),
            false,
            None,
            None,
            loc,
        );
        assert!(ast.dependent_member_found(lit).is_empty());
        assert!(!ast.note_dependent_member_found(lit, &[d1]));
        assert!(ast.dependent_member_found(dm).is_empty());
        assert!(!ast.note_dependent_member_found(dm, &[]));
        assert!(ast.note_dependent_member_found(dm, &[d1, d2]));
        assert!(!ast.note_dependent_member_found(dm, &[d2]));
        assert_eq!(ast.dependent_member_found(dm), vec![d1, d2]);
    }
}
