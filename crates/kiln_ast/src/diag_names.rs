//! [`TypeNames`] for diagnostics: how declarations, expressions and
//! values print inside types in a diagnostic argument (clang's
//! `FormatASTNodeDiagnosticArgument` with the context's printing policy).
//! Sema's diagnostics use it (`kiln_sema::names::SemaNames`), and so do
//! the sanitizer type descriptors of codegen, whose names clang formats with
//! the same diagnostic printer (`EmitCheckTypeDescriptor`; spec/codegen.md
//! "Sanitizers", WP-1158).

use std::sync::OnceLock;

use crate::decl::DeclKind;
use crate::expr::ExprKind;
use crate::ids::LambdaId;
use crate::types::TypeNames;
use crate::{Ast, ConstValueId, DeclId, ExprId, QualType};
use kiln_source::FileId;
use kiln_source::fx::FxHashMap;
use kiln_source::symbol::Symbol;

/// Source and unnamed-type names shared by the substitution headers in one dump.
#[derive(Debug)]
pub struct SubstKeyNames {
    pub(crate) main: Option<FileId>,
    lambda_ordinals: Vec<u32>,
    local_tag_owner_ordinals: OnceLock<FxHashMap<DeclId, u32>>,
}

impl SubstKeyNames {
    pub(crate) fn new(ast: &Ast, main: Option<FileId>) -> Self {
        let lambdas = &ast.exprs.lambdas;
        let mut owner_counts = FxHashMap::<DeclId, u32>::default();
        let mut lambda_ordinals = vec![0; lambdas.len() + 1];
        for (index, ordinal) in lambda_ordinals.iter_mut().enumerate().skip(1) {
            let closure = lambdas.get(LambdaId::new(index as u32)).closure;
            if let Some(owner) = ast.closure_owner(closure) {
                let count = owner_counts.entry(ast.first(owner)).or_default();
                *count += 1;
                *ordinal = *count;
            }
        }
        Self { main, lambda_ordinals, local_tag_owner_ordinals: OnceLock::new() }
    }

    pub(crate) fn lambda_ordinal(&self, lambda: LambdaId) -> u32 {
        self.lambda_ordinals[lambda.index() as usize]
    }

    pub(crate) fn local_tag_owner_ordinal(&self, ast: &Ast, owner: DeclId) -> u32 {
        let ordinals = self.local_tag_owner_ordinals.get_or_init(|| {
            let mut counts = FxHashMap::default();
            let mut ordinals = FxHashMap::default();
            for i in 1..ast.decls.len() as u32 {
                let decl = DeclId::new(i);
                let node = ast.decls.get(decl);
                if node.name().is_empty()
                    || !matches!(
                        node.kind(),
                        DeclKind::Var
                            | DeclKind::Field
                            | DeclKind::Typedef
                            | DeclKind::TypeAlias
                            | DeclKind::EnumConstant
                    )
                {
                    continue;
                }
                let Some(function) = local_tag_owner_scope(ast, decl) else { continue };
                let count = counts.entry((function, node.kind(), node.name())).or_insert(1);
                if *count > 1 {
                    ordinals.insert(decl, *count);
                }
                if ast.first(decl) == decl {
                    *count += 1;
                }
            }
            ordinals
        });
        ordinals.get(&owner).copied().unwrap_or(1)
    }
}

pub(crate) fn local_tag_owner_scope(ast: &Ast, decl: DeclId) -> Option<DeclId> {
    let node = ast.decls.get(decl);
    let ctx = node.ctx()?;
    let scope = if node.kind() == DeclKind::EnumConstant { ast.decls.get(ctx).ctx()? } else { ctx };
    (scope.index() < decl.index() && ast.decls.get(scope).kind().is_function()).then_some(scope)
}

/// Prints names from an AST.
#[derive(Debug, Clone, Copy)]
#[allow(clippy::struct_excessive_bools, reason = "independent diagnostic printing switches")]
pub struct DiagNames<'s> {
    ast: &'s Ast,
    /// Where unnamed tags' locations resolve (`(lambda at F:L:C)`).
    sources: Option<&'s kiln_source::SourceManager>,
    /// A closure type in a scope prints as `(lambda)` (clang 22:
    /// `'f()::(lambda)::operator()<int>'`) rather than `(anonymous class)`
    /// (clang 19).
    closure_as_lambda: bool,
    /// [`TypeNames::clang_compat`]: the `-fclang-compat` level.
    clang_compat: u32,
    /// A function template specialization whose own arguments print with
    /// their types ([`Self::typed_args_of`]).
    typed_args: Option<DeclId>,
    /// [`TypeNames::c_lang`]: `Some(c23)` for a C translation unit.
    c_lang: Option<bool>,
    /// A specialization prints its canonical template arguments, not
    /// the ones it was first named with ([`Self::canonical_args`]).
    canonical_args: bool,
    /// A class or enumeration declared in a function prints its scope
    /// through the function (`f()::error`), not unqualified as clang's
    /// `TypePrinter::AppendScope` prints it ([`Self::thrown_types`]).
    local_types: bool,
    /// Print floating-point template arguments losslessly with shortest
    /// round-trip digits and type suffix ([`Self::exact_floats`], WP-3883).
    /// Default `false` keeps clang's 6-digit `%e` spelling for diagnostics;
    /// enabled for kiln's tool-facing dumps.
    exact_floats: bool,
    /// Print only the base name of the file in unnamed-tag locations
    /// (`(anonymous struct at x.cpp:10:3)`, [`Self::basename_locations`]).
    basename_locations: bool,
    key_arguments: bool,
    subst_names: Option<&'s SubstKeyNames>,
    positional_arg_profiles: bool,
    /// Every template parameter prints by position
    /// ([`with_param_positions`](Self::with_param_positions)).
    param_positions: bool,
    /// [`crate::dump::AstNames::shared_part`].
    shared_part: Option<&'s std::cell::Cell<bool>>,
}

impl<'s> DiagNames<'s> {
    /// Names for `ast`, whose unnamed tags print their location in
    /// `sources`, as `-fclang-compat=<clang_compat>` prints them.
    pub fn new(
        ast: &'s Ast,
        sources: Option<&'s kiln_source::SourceManager>,
        clang_compat: u32,
    ) -> Self {
        DiagNames {
            ast,
            sources,
            closure_as_lambda: clang_compat >= 22,
            clang_compat,
            typed_args: None,
            c_lang: None,
            canonical_args: false,
            local_types: false,
            exact_floats: false,
            basename_locations: false,
            key_arguments: false,
            subst_names: None,
            positional_arg_profiles: false,
            param_positions: false,
            shared_part: None,
        }
    }

    /// Names a template parameter by its position (depth, index and
    /// pack-ness) wherever it appears, canonical or not, instead of by its
    /// name (spec/ast.md §18.14.13): text for
    /// [`same_but_parm_names`](crate::types::same_but_parm_names), not to
    /// show.
    pub(crate) fn with_param_positions(self) -> Self {
        Self { param_positions: true, ..self }
    }

    /// Displays positional parameter identities and pack boundaries in keys.
    pub(crate) fn for_key_arguments(self) -> Self {
        Self { key_arguments: true, ..self }
    }

    pub(crate) fn with_subst_names(self, names: Option<&'s SubstKeyNames>) -> Self {
        Self { subst_names: names, ..self }
    }

    /// Reports in `shared` a part of the printed name that another entity's
    /// name can share.
    pub(crate) fn noting_shared_part(self, shared: &'s std::cell::Cell<bool>) -> Self {
        Self { shared_part: Some(shared), ..self }
    }

    /// The written declaration anchoring a substitution header. A keyed
    /// default identifies its written parameter even if first use found a
    /// different redeclaration of the owning template.
    #[expect(clippy::disallowed_methods, reason = "position: substitution key output")]
    pub(crate) fn key_decl_origin(&self, decl: DeclId, parameter: Option<DeclId>) -> DeclId {
        let ast = self.ast;
        if let Some(parameter) = parameter {
            let written = crate::written_refs::WrittenRefs::subst_written_decl(ast, decl);
            return ast
                .redecls_of(written)
                .find(|&r| {
                    ast.template_info(r).is_some_and(|t| {
                        let head = ast.templates.param_list(t.params);
                        ast.lists.iter::<DeclId>(head.params).any(|p| p == parameter)
                    })
                })
                .unwrap_or(parameter);
        }
        if let Some((friend, _)) = self.key_expression_names().subst_friend_origin(decl) {
            return friend;
        }
        ast.redecls_of(decl)
            .min_by_key(|&r| {
                let pattern = ast.template_info(r).and_then(|t| t.pattern).unwrap_or(r);
                let def = ast.decls.get(pattern).misc().is_definition();
                let written = self.sources.and_then(|sm| {
                    let loc = ast.decls.get(r).loc();
                    let p = sm.line_col(sm.spelling_loc(loc))?;
                    let file = sm.file_name(p.file);
                    let base = file.rsplit(['/', '\\']).next().unwrap_or(file);
                    Some((base, p.line, p.col))
                });
                (!def, written)
            })
            .unwrap_or(decl)
    }

    pub(crate) fn write_key_function(&self, decl: DeclId, out: &mut String) {
        self.key_expression_names().write_subst_function_decl(decl, out);
    }

    /// Keeps the written type-id, using position in expression arguments
    /// whose canonical profile can retain the first use's parameter name.
    pub(crate) fn for_dependent_alias_root(self) -> Self {
        Self { positional_arg_profiles: true, ..self }
    }

    fn positional_expr_names(&self) -> crate::dump::AstNames<'s> {
        crate::dump::AstNames {
            param_positions: self.param_positions,
            ..crate::dump::AstNames::new(self.ast)
        }
    }

    fn key_expression_names(&self) -> crate::dump::AstNames<'s> {
        let names = match self.sources {
            Some(sm) => crate::dump::AstNames::with_sources(self.ast, sm),
            None => crate::dump::AstNames::new(self.ast),
        };
        crate::dump::AstNames {
            basename_locations: self.basename_locations,
            exact_floats: self.exact_floats,
            key: self.key_arguments,
            subst_key_args: self.key_arguments,
            subst_names: self.subst_names,
            positional_template_parms: self.positional_arg_profiles,
            expr_types: if self.key_arguments {
                crate::types::PrintOptions::CANONICAL
            } else {
                names.expr_types
            },
            dedup_nns_template_kw: self.clang_compat >= 22,
            shared_part: self.shared_part,
            ..names
        }
    }

    /// `q` as clang formats a type diagnostic argument
    /// (`ConvertTypeToDiagnosticString` with no modifier and no other
    /// arguments): `'T'`, or `'T' (aka 'U')` when the desugared spelling
    /// differs; a vector type adds ` (vector of N 'E' values)`. clang's
    /// `desugarForDiagnostic` does not desugar `__builtin_va_list` (the
    /// typedef `va_list`, when known), so a difference only there gives
    /// no `aka`.
    pub fn type_arg(&self, q: QualType, va_list: Option<QualType>) -> String {
        use crate::types::{PrintOptions, aka, print_type, vector_diag_arg};
        let types = &self.ast.types;
        if let Some(v) = vector_diag_arg(types, self, q, self.clang_compat >= 22) {
            return v;
        }
        let s = print_type(types, self, q, PrintOptions::SUGARED);
        let a = aka(types, self, q).filter(|a| {
            va_list.is_none_or(|v| {
                let vc = print_type(types, self, v, PrintOptions::CANONICAL);
                s.replace("__builtin_va_list", &vc) != *a
            })
        });
        match a {
            Some(a) => format!("'{s}' (aka '{a}')"),
            None => format!("'{s}'"),
        }
    }

    /// Names for `ast` alone.
    pub fn of_ast(ast: &'s Ast) -> Self {
        DiagNames {
            ast,
            sources: None,
            closure_as_lambda: false,
            clang_compat: 22,
            typed_args: None,
            c_lang: None,
            canonical_args: false,
            local_types: false,
            exact_floats: false,
            basename_locations: false,
            key_arguments: false,
            subst_names: None,
            positional_arg_profiles: false,
            param_positions: false,
            shared_part: None,
        }
    }

    /// These names, printing floating-point template arguments losslessly
    /// with shortest round-trip digits and type suffix (WP-3883), for
    /// kiln's own dumps rather than clang-matching diagnostics.
    #[must_use]
    pub fn exact_floats(self) -> Self {
        DiagNames { exact_floats: true, ..self }
    }

    /// These names, printing the template arguments of function template
    /// specialization `f` with their types (`'f<2U>'`, `'g<3UL, int>'`):
    /// clang's `FunctionDecl::getNameForDiagnostic` prints them without
    /// the template parameter list, so `shouldIncludeTypeForArgument` is
    /// true for each (spec/diag.md §5). Nested template-ids keep their
    /// own rule (`'f<X<2>>'`).
    #[must_use]
    pub fn typed_args_of(self, f: DeclId) -> Self {
        DiagNames { typed_args: Some(f), ..self }
    }

    /// These names, printing every specialization with its canonical
    /// template arguments (`measure<Vec>` however the first use spelled
    /// them: `measure<VecAlias>`), so a name does not depend on which
    /// use instantiated it first (kiln's own dumps: spec/ast.md §18.9.5).
    #[must_use]
    pub fn canonical_args(self) -> Self {
        DiagNames { canonical_args: true, ..self }
    }

    /// These names as the note of an uncaught exception spells the
    /// exception object's type ([`Self::thrown_type_name`], WP-3408):
    /// every specialization with its canonical arguments
    /// ([`Self::canonical_args`]), and a class or enumeration declared in a
    /// function (not a closure type, which prints `(lambda at F:L:C)`)
    /// with its scope through the function, as clang 22 prints such a
    /// class as the scope of another name (`NamedDecl::printQualifiedName`:
    /// `f()::error`, `q::k(int)::error`, `f()::outer::inner`), at every
    /// compatibility level and inside template arguments too
    /// (`box<f()::error>`). clang's own diagnostics print the class
    /// itself unqualified (`error`), which can equal a namespace-scope
    /// class's spelling.
    #[must_use]
    pub fn thrown_types(self) -> Self {
        DiagNames { canonical_args: true, local_types: true, ..self }
    }

    /// The type of an exception object, `q` with its sugar and top-level
    /// cv-qualifiers removed ([except.throw]/3), as the uncaught-exception
    /// note spells it (spec/oven.md "Exceptions", WP-3408): clang's
    /// spelling of a canonical type in a diagnostic (an inline namespace
    /// left out only when it is redundant, `(anonymous namespace)::`,
    /// `(lambda at F:L:C)`) with [`Self::thrown_types`]'s rule for types
    /// declared in a function. One rule however the operand was written
    /// (`lib::v0::error`, `lib::error`, an alias, a template parameter).
    pub fn thrown_type_name(&self, q: QualType) -> String {
        let names = self.thrown_types();
        let t = self.ast.types.canonical(q).without_quals();
        crate::types::print_type(&self.ast.types, &names, t, crate::types::PrintOptions::CANONICAL)
    }

    /// `l`, canonical under [`Self::canonical_args`].
    fn args(&self, l: crate::ids::ArgListId) -> crate::ids::ArgListId {
        if self.canonical_args { self.ast.types.canonical_args(l) } else { l }
    }

    /// Writes the arguments `l` of specialization `d` with `names` (these
    /// names, or a copy of them): as first named, or under
    /// [`Self::canonical_args`] canonical and scoped (a canonical type has
    /// no qualifier as written to print: `measure<lib::Item>`).
    pub fn write_spec_args(
        &self,
        names: &DiagNames<'_>,
        d: DeclId,
        l: crate::ids::ArgListId,
        out: &mut String,
    ) {
        if self.canonical_args {
            let l = self.ast.types.canonical_args(l);
            crate::types::write_arg_list_scoped_of(&self.ast.types, names, d, l, out);
        } else {
            crate::types::write_arg_list_of(&self.ast.types, names, d, l, out);
        }
    }

    /// These names, printing a C translation unit (`Some(c23)`) as
    /// clang's C printing policy does ([`TypeNames::c_lang`]).
    #[must_use]
    pub fn with_c_lang(self, c_lang: Option<bool>) -> Self {
        DiagNames { c_lang, ..self }
    }

    /// These names, printing a closure type in a scope as `(lambda)` at
    /// every `-fclang-compat` level (kiln's own dumps, which no clang
    /// prints: spec/sema.md §7.5.1).
    #[must_use]
    pub fn closures_as_lambda(self) -> Self {
        DiagNames { closure_as_lambda: true, ..self }
    }

    /// These names, printing only the file base name in unnamed-tag locations
    /// (`(anonymous struct at x.cpp:10:3)` instead of a cwd-relative path;
    /// spec/ast.md §18.6, WP-3895).
    #[must_use]
    pub fn basename_locations(self) -> Self {
        DiagNames { basename_locations: true, ..self }
    }

    /// An explicit class template specialization named as a lookup
    /// context ("no type named 'x' in '`std::hash<monostate>`'"): clang's
    /// `TypePrinter::printTag` prints its arguments as written in the
    /// specialization (`getTypeAsWritten`), so a type argument is not
    /// scoped ([temp.expl.spec]/1). `None` for any other declaration.
    pub fn explicit_spec_context(&self, d: DeclId) -> Option<String> {
        let (_, info) = self.ast.spec_info(d)?;
        if info.kind != crate::templates::SpecKind::ExplicitSpecialization {
            return None;
        }
        let mut s = String::new();
        self.write_decl_name(d, true, &mut s);
        crate::types::write_arg_list_of(&self.ast.types, self, d, info.print_args, &mut s);
        Some(s)
    }

    fn simple(&self, d: DeclId) -> Option<String> {
        let name = self.ast.decls.get(d).name();
        let s = self.ast.names.simple_spelling(name, self.ast.symbols()).unwrap_or_else(|| {
            // Constructor, destructor and conversion-function names
            // (`X`, `~X`, `operator int`, a conversion function template
            // specialization by its substituted target type).
            let mut s = String::new();
            crate::dump::AstNames {
                exact_floats: self.exact_floats,
                ..crate::dump::AstNames::new(self.ast)
            }
            .write_name(d, &mut s);
            s
        });
        (!s.is_empty()).then_some(s)
    }

    fn write_unscoped(&self, d: DeclId, out: &mut String) {
        if let Some(s) = self.simple(d) {
            out.push_str(&s);
        } else {
            // `(unnamed struct at F:L:C)`, `(lambda at F:L:C)`, ...
            let base = match self.sources {
                Some(sm) => crate::dump::AstNames::with_sources(self.ast, sm),
                None => crate::dump::AstNames::new(self.ast),
            };
            let mut names = crate::dump::AstNames { exact_floats: self.exact_floats, ..base };
            if self.basename_locations {
                names = names.with_basename_locations();
            }
            names.write_unscoped_decl_name(d, out);
        }
    }

    /// clang `NamespaceDecl::isRedundantInlineQualifierFor`: inline
    /// namespace `ns` can be left out of a scope printed before
    /// `name_in_scope` when the enclosing (non-transparent) context's
    /// lookup table has as many entries for that name as `ns`'s own
    /// (the inline namespace's names are entered in its parents too).
    fn redundant_inline(&self, ns: DeclId, name_in_scope: crate::names::DeclName) -> bool {
        if name_in_scope.is_empty()
            || !self
                .ast
                .decls
                .namespace(self.ast.first(ns))
                .is_some_and(crate::decl::NamespaceData::is_inline)
        {
            return false;
        }
        let mut parent = self.ast.decls.get(ns).ctx();
        while let Some(p) = parent
            && matches!(self.ast.decls.get(p).kind(), DeclKind::LinkageSpec | DeclKind::Export)
        {
            parent = self.ast.decls.get(p).ctx();
        }
        let Some(parent) = parent else { return false };
        self.ast.lookup_local(ns, name_in_scope).len()
            == self.ast.lookup_local(parent, name_in_scope).len()
    }

    fn write_scope(&self, d: DeclId, out: &mut String) {
        let mut chain = Vec::new();
        let mut name_in_scope = self.ast.decls.get(d).name();
        let mut cur = self.ast.decls.get(d).ctx();
        // clang `TypePrinter::AppendScope` stops at the first function
        // scope: a local type prints without the scope of the function
        // that holds it (`(unnamed enum at …)` in `A::k`, not `A::…`).
        let is_type = matches!(self.ast.decls.get(d).kind(), DeclKind::CXXRecord | DeclKind::Enum);
        let is_enumerator = self.ast.decls.get(d).kind() == DeclKind::EnumConstant;
        let own_ctx = cur;
        while let Some(c) = cur {
            let n = self.ast.decls.get(c);
            if is_type && (n.kind().is_function() || n.kind() == DeclKind::FunctionTemplate) {
                break;
            }
            match n.kind() {
                DeclKind::Namespace if self.redundant_inline(c, name_in_scope) => {}
                DeclKind::Namespace => {
                    chain.push(self.simple(c).unwrap_or_else(|| "(anonymous namespace)".into()));
                    name_in_scope = n.name();
                }
                // [dcl.enum]/11: an unscoped enumerator is declared in the
                // scope enclosing its enumeration, so clang's
                // `printNestedNameSpecifier` skips an unscoped enumeration
                // (`S::m`, not `S::(unnamed enum ...)::m`; WP-929). clang 19
                // skips only an enumerator's own enumeration (a type defined
                // in an enumerator's initializer is `E::S`); clang 22 skips
                // every unscoped one (`S`).
                DeclKind::Enum
                    if (self.clang_compat >= 22 || (is_enumerator && cur == own_ctx))
                        && !self
                            .ast
                            .decls
                            .enumeration(self.ast.definition(c).unwrap_or(c))
                            .is_some_and(crate::decl::EnumData::is_scoped) => {}
                // clang 22 `AppendScope`: an unnamed class, or a class or
                // enumeration declared in a function, prints its qualified
                // name through the functions (`printQualifiedName`:
                // `n::f(int)::L::In`, `O::(unnamed struct)::In`).
                DeclKind::CXXRecord | DeclKind::Enum
                    if is_type
                        && self.clang_compat >= 22
                        && self.ast.closure_lambda(c).is_none()
                        && (self.unnamed_tag(c) || self.in_local_scope(c)) =>
                {
                    let mut s = String::new();
                    self.write_decl_scope(c, &mut s);
                    self.write_scope_tag(c, &mut s);
                    chain.push(s);
                    break;
                }
                // clang 19 `AppendScope` prints nothing for an unnamed
                // class (its enclosing scopes stay: `O::In`).
                DeclKind::CXXRecord | DeclKind::Enum if is_type && self.unnamed_tag(c) => {
                    name_in_scope = n.name();
                }
                DeclKind::CXXRecord | DeclKind::Enum => {
                    let mut s = String::new();
                    self.write_unscoped(c, &mut s);
                    if let Some(args) = self.specialization_args(c) {
                        // clang `AppendScope` / `printNestedNameSpecifier`
                        // print a specialization's canonical arguments,
                        // which carry no sugar to suppress their scope
                        // (`std::Ptr<std::D<int>>::g`, WP-172).
                        crate::types::write_arg_list_scoped_of(
                            &self.ast.types,
                            self,
                            c,
                            args,
                            &mut s,
                        );
                    }
                    chain.push(s);
                    name_in_scope = n.name();
                }
                _ => {}
            }
            cur = n.ctx();
        }
        for c in chain.iter().rev() {
            out.push_str(c);
            out.push_str("::");
        }
    }
}

impl DiagNames<'_> {
    /// Class `d` declared inside a function, as clang's
    /// `NamedDecl::printQualifiedName` prints it: unqualified directly in
    /// the function, else scoped through it (`f()::L::N`). `None` outside
    /// a function.
    pub fn local_class_decl_name(&self, d: DeclId) -> Option<String> {
        if !self.in_local_scope(d) {
            return None;
        }
        let mut s = String::new();
        let in_fn = self.ast.decls.get(d).ctx().is_some_and(|c| {
            self.ast.decls.get(c).kind().is_function() || self.ast.closure_lambda(c).is_some()
        });
        if !in_fn {
            self.write_decl_scope(d, &mut s);
        }
        self.write_unscoped(d, &mut s);
        Some(s)
    }

    /// Whether a function or closure type encloses `d`.
    fn in_local_scope(&self, d: DeclId) -> bool {
        let mut cur = self.ast.decls.get(d).ctx();
        while let Some(c) = cur {
            if self.ast.decls.get(c).kind().is_function() || self.ast.closure_lambda(c).is_some() {
                return true;
            }
            cur = self.ast.decls.get(c).ctx();
        }
        false
    }

    /// The scope of function `d` as clang's
    /// `NamedDecl::printNestedNameSpecifier` prints it: an enclosing
    /// function as `f(int)`, a closure type as `(anonymous class)`
    /// (`(lambda)` under clang 22 compatibility).
    fn write_decl_scope(&self, d: DeclId, out: &mut String) {
        let mut chain = Vec::new();
        let mut name_in_scope = self.ast.decls.get(d).name();
        let mut cur = self.ast.decls.get(d).ctx();
        while let Some(c) = cur {
            let n = self.ast.decls.get(c);
            let k = n.kind();
            if k == DeclKind::Namespace && self.redundant_inline(c, name_in_scope) {
                cur = n.ctx();
                continue;
            }
            name_in_scope = n.name();
            if k.is_function() {
                let mut s = String::new();
                self.write_unscoped(c, &mut s);
                s.push('(');
                if let Some(ty) = n.ty()
                    && let Some(p) = self.ast.types.proto(ty)
                {
                    let params = self.ast.types.params(p).to_vec();
                    for (i, &q) in params.iter().enumerate() {
                        if i > 0 {
                            s.push_str(", ");
                        }
                        crate::types::write_type(
                            &self.ast.types,
                            self,
                            q,
                            crate::types::PrintOptions::SUGARED,
                            &mut s,
                        );
                    }
                    if p.variadic() {
                        s.push_str(if params.is_empty() { "..." } else { ", ..." });
                    }
                }
                s.push(')');
                chain.push(s);
            } else if self.ast.closure_lambda(c).is_some() {
                chain.push(
                    if self.closure_as_lambda { "(lambda)" } else { "(anonymous class)" }.into(),
                );
            } else if matches!(k, DeclKind::Namespace | DeclKind::CXXRecord | DeclKind::Enum) {
                let mut s = String::new();
                self.write_scope_component(c, &mut s);
                chain.push(s);
            }
            cur = n.ctx();
        }
        for c in chain.iter().rev() {
            out.push_str(c);
            out.push_str("::");
        }
    }

    /// Whether class or enumeration `d` is unnamed and has no typedef
    /// name for linkage purposes.
    fn unnamed_tag(&self, d: DeclId) -> bool {
        self.ast.decls.get(d).name().is_empty() && self.ast.decls.typedef_for_anon(d).is_none()
    }

    /// Class or enumeration `c` as the last component of clang 22's
    /// qualified scope name: its name with its arguments, or
    /// `(unnamed struct)` (`(anonymous union)` for an anonymous member,
    /// `(unnamed enum)`), without a location.
    fn write_scope_tag(&self, c: DeclId, s: &mut String) {
        if !self.unnamed_tag(c) {
            self.write_scope_component(c, s);
            return;
        }
        match self.ast.decls.record(c) {
            Some(r) => {
                let anonymous = r.defn.contains(crate::decl::DefinitionBits::ANONYMOUS);
                s.push_str(if anonymous { "(anonymous " } else { "(unnamed " });
                s.push_str(r.tag.keyword());
                s.push(')');
            }
            None => s.push_str("(unnamed enum)"),
        }
    }

    /// One namespace, class or enumeration of a scope.
    fn write_scope_component(&self, c: DeclId, s: &mut String) {
        if self.ast.decls.get(c).kind() == DeclKind::Namespace {
            s.push_str(&self.simple(c).unwrap_or_else(|| "(anonymous namespace)".into()));
            return;
        }
        self.write_unscoped(c, s);
        if let Some(args) = self.specialization_args(c) {
            self.write_spec_args(self, c, args, s);
        }
    }
}

impl TypeNames for DiagNames<'_> {
    fn clang_compat(&self) -> u32 {
        self.clang_compat
    }

    fn c_lang(&self) -> Option<bool> {
        self.c_lang
    }

    fn specialization_args(&self, decl: DeclId) -> Option<crate::ids::ArgListId> {
        if self.key_arguments {
            return self.key_expression_names().key_spec_args(decl);
        }
        self.ast.spec_print_args(decl).map(|l| self.args(l))
    }

    fn preferred_name(&self, decl: DeclId) -> Option<QualType> {
        if self.key_arguments {
            return None;
        }
        self.ast.preferred_name_of(decl)
    }

    fn args_as_written(&self, decl: DeclId) -> Option<crate::ids::ArgListId> {
        if self.canonical_args || self.ast.decls.get(decl).kind() != DeclKind::CXXRecord {
            return None;
        }
        // A partial specialization prints its converted arguments, as
        // clang's injected class name does (`P<T, 1>`); its written ones
        // (WP-3016) are for tooling.
        if self.ast.partial_spec_info(decl).is_some() {
            return None;
        }
        self.ast.templates.args_as_written(decl)
    }

    fn tag_keyword(&self, decl: DeclId) -> &'static str {
        self.ast.decls.record(decl).map_or("struct", |r| r.tag.keyword())
    }

    fn tag_named_by_typedef(&self, decl: DeclId) -> bool {
        self.ast.decls.typedef_for_anon(decl).is_some()
            || self.ast.decls.typedef_for_anon(self.ast.first(decl)).is_some()
    }

    fn write_decl_name(&self, decl: DeclId, scoped: bool, out: &mut String) {
        if self.key_arguments
            && scoped
            && self.key_expression_names().write_subst_scoped_decl(decl, out)
        {
            return;
        }
        if self.param_positions && crate::dump::write_param_position(self.ast, decl, out) {
            return;
        }
        let k = self.ast.decls.get(decl).kind();
        let anon_record = !scoped
            && self
                .ast
                .decls
                .record(decl)
                .is_some_and(|r| r.defn.contains(crate::decl::DefinitionBits::ANONYMOUS));
        if scoped
            && (k.is_function() || k == DeclKind::FunctionTemplate)
            && self.in_local_scope(decl)
        {
            self.write_decl_scope(decl, out);
        } else if scoped
            && self.local_types
            && matches!(k, DeclKind::CXXRecord | DeclKind::Enum)
            && self.ast.closure_lambda(decl).is_none()
            && self.in_local_scope(decl)
        {
            // [`Self::thrown_types`]: through the function (`f()::error`).
            self.write_decl_scope(decl, out);
        } else if scoped || anon_record {
            self.write_scope(decl, out);
        }
        self.write_unscoped(decl, out);
        // A function template specialization prints its arguments
        // (clang `getNameForDiagnostic`): `f<int>`.
        if self.ast.decls.get(decl).kind().is_function()
            && let Some((_, info)) = self.ast.spec_info(decl)
        {
            let typed = DiagNames { typed_args: Some(decl), ..*self };
            self.write_spec_args(&typed, decl, info.print_args, out);
        }
    }

    fn key_arguments(&self) -> bool {
        self.key_arguments
    }

    fn key_nns(&self) -> bool {
        self.key_arguments
    }

    fn write_key_arg_expr(&self, expr: ExprId, out: &mut String) {
        self.key_expression_names().write_key_arg_expr(expr, out);
    }

    fn write_profiled_arg_expr(&self, expr: ExprId, out: &mut String) {
        if self.positional_arg_profiles {
            self.key_expression_names().write_expr(expr, out);
        } else {
            self.write_expr(expr, out);
        }
    }

    fn write_expr(&self, expr: ExprId, out: &mut String) {
        if self.key_arguments {
            self.key_expression_names().write_expr(expr, out);
            return;
        }
        if self.ast.templates.pack_index_origin.contains(expr) {
            if self.param_positions {
                self.positional_expr_names().write_expr(expr, out);
                return;
            }
            TypeNames::write_expr(self.ast, expr, out);
            return;
        }
        let n = self.ast.exprs.get(expr);
        match n.kind() {
            // clang `VisitDeclRefExpr`: the qualifier as written, then the
            // name (`H<ns::s::S1>`, WP-186).
            ExprKind::DeclRefExpr => {
                if let Some(q) = self.ast.exprs.decl_ref_extra(expr).and_then(|x| x.qualifier) {
                    crate::types::write_nns(&self.ast.types, self, q, out);
                }
                if self.param_positions
                    && crate::dump::write_param_position(self.ast, self.ast.exprs.decl(expr), out)
                {
                    return;
                }
                out.push_str(&self.simple(self.ast.exprs.decl(expr)).unwrap_or_default());
            }
            ExprKind::ConstantExpr | ExprKind::ImplicitCastExpr => {
                self.write_expr(self.ast.exprs.operand(expr), out);
            }
            // Kept as written (clang `printPretty`): `typeof (i)`.
            ExprKind::ParenExpr => {
                out.push('(');
                self.write_expr(self.ast.exprs.operand(expr), out);
                out.push(')');
            }
            // Everything else (`noexcept(sizeof(int) == 4)` in a
            // function type, ...) prints as clang's `printPretty`,
            // preserving `dedup_nns_template_kw` for dependent
            // nested-name-specifiers inside the expression (WP-4875).
            _ => crate::dump::AstNames {
                param_positions: self.param_positions,
                dedup_nns_template_kw: self.clang_compat >= 22,
                ..crate::dump::AstNames::new(self.ast)
            }
            .write_expr(expr, out),
        }
    }

    fn write_value(&self, ty: QualType, value: ConstValueId, out: &mut String) {
        // The constant printer in template-argument style (clang
        // `TemplateArgument::print` / `printIntegral`): enumerators by
        // qualified name (`S<E::a>`), characters as literals (`C<'x'>`),
        // class, pointer and floating values (§6.10). Substitution-key headers
        // use key-mode declaration and value naming so template-argument
        // equivalence ([temp.type]/2) is preserved across pointer, reference,
        // member-pointer, reflection, and class-type NTTP values.
        if self.key_arguments {
            crate::dump::AstNames { key: true, ..self.key_expression_names() }
                .write_value(ty, value, out);
            return;
        }
        crate::dump::AstNames {
            param_positions: self.param_positions,
            exact_floats: self.exact_floats,
            ..crate::dump::AstNames::new(self.ast)
        }
        .write_value(ty, value, out);
    }

    fn write_value_typed(&self, ty: QualType, value: ConstValueId, out: &mut String) {
        if self.key_arguments {
            crate::dump::AstNames { key: true, ..self.key_expression_names() }
                .write_value_typed(ty, value, out);
            return;
        }
        crate::dump::AstNames {
            param_positions: self.param_positions,
            exact_floats: self.exact_floats,
            ..crate::dump::AstNames::new(self.ast)
        }
        .write_value_typed(ty, value, out);
    }

    fn arg_includes_type(&self, template: DeclId, index: usize) -> bool {
        self.typed_args == Some(template) || self.ast.nttp_has_deduced_type(template, index)
    }

    fn write_symbol(&self, sym: Symbol, out: &mut String) {
        out.push_str(self.ast.symbols().as_str(sym));
    }

    fn param_positions(&self) -> bool {
        self.param_positions
    }

    fn write_template_param(&self, associated: DeclId, index: u32, out: &mut String) {
        if self.param_positions
            && crate::dump::write_replaced_param_position(self.ast, associated, index, out)
        {
            return;
        }
        self.ast.write_replaced_param(associated, index, out);
    }
}
