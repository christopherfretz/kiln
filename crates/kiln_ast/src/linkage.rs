//! Linkage ([basic.link]) and language linkage ([dcl.link]) of a
//! declaration (spec/ast.md §4.5, WP-2025).
//!
//! Two computations live here so that every client asks the same one:
//!
//! - [`Ast::linkage`], the language rule of [basic.link]/3-4 (a local
//!   entity has none, a member takes its class's), which reflection's
//!   `has_*_linkage` queries and sema's redeclaration checks read;
//! - [`Ast::is_extern_c`], whether a function or variable has C language
//!   linkage, which mangling (`kiln_abi::mangle::is_extern_c`), codegen
//!   and sema's [dcl.link]/6 redeclaration checks read.
//!
//! [`Ast::language_linkage`] combines them for tooling clients, which
//! read the `Ast` after the translation unit, when `Sema` is gone.

use kiln_source::fx::FxHashMap;

use crate::Ast;
use crate::consts::{ConstValue, PtrBase, Scalar};
use crate::decl::{
    ConstexprKind, DeclKind, FnStorage, LinkageLang, NamespaceData, TemplLinkKind, VarStorage,
};
use crate::ids::{ArgListId, ConstValueId, DeclId, QualType, TemplateNameId};
use crate::reflect::Reflectee;
use crate::templates::SpecKind;
use crate::types::{ArgView, TemplateName, TypeView};

/// The linkage of a name ([basic.link]/2).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Linkage {
    /// No linkage: a local entity, a member of a class without linkage,
    /// an unnamed class, or a declaration that is no entity with a name
    /// (a data member, an enumerator, a parameter, an alias, ...).
    None,
    /// Internal linkage.
    Internal,
    /// Module linkage (attached to a named module, not exported).
    Module,
    /// External linkage.
    External,
}

/// Strength order: `None < Internal < Module < External`.
const fn linkage_rank(l: Linkage) -> u8 {
    match l {
        Linkage::None => 0,
        Linkage::Internal => 1,
        Linkage::Module => 2,
        Linkage::External => 3,
    }
}

/// The weaker of two linkages.
const fn weaker(a: Linkage, b: Linkage) -> Linkage {
    if linkage_rank(a) <= linkage_rank(b) { a } else { b }
}

/// The language linkage of a function or variable ([dcl.link]/1).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LanguageLinkage {
    /// C++ language linkage (the default, [dcl.link]/2).
    Cxx,
    /// C language linkage (`extern "C"`).
    C,
    /// None: not a function or variable, or one whose name has no
    /// external linkage ([dcl.link]/1 gives a language linkage only to
    /// functions and variables whose names have external linkage).
    None,
}

/// How many context links a walk follows at most.
const MAX_CTX: usize = 1024;

fn is_record_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    )
}

fn is_function_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
    )
}

impl Ast {
    /// The language linkage of `d` ([dcl.link]): [`LanguageLinkage::C`]
    /// for a function or variable with C language linkage
    /// ([`Ast::is_extern_c`]), [`LanguageLinkage::Cxx`] for any other
    /// function or variable whose name has external linkage
    /// ([`Ast::linkage`]), [`LanguageLinkage::None`] for everything else:
    /// types, namespaces, templates (their pattern has the linkage),
    /// non-static data members, enumerators, parameters, deduction
    /// guides, local variables, and functions and variables with
    /// internal or module linkage. Answered from any declaration of the
    /// entity: a redeclaration has its first declaration's
    /// ([dcl.link]/6). A member of a class, a static data member
    /// included, has C++ language linkage even in an `extern "C"` block
    /// ([dcl.link]/5); a block-scope `extern` declaration has that of
    /// the linkage specification around its function.
    pub fn language_linkage(&self, d: DeclId) -> LanguageLinkage {
        let k = self.decls.get(d).kind();
        let fn_or_var =
            matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization) || is_function_kind(k);
        if !fn_or_var {
            return LanguageLinkage::None;
        }
        let linkage = self.linkage(d);
        if self.is_extern_c(d) && linkage != Linkage::None {
            LanguageLinkage::C
        } else if linkage == Linkage::External {
            LanguageLinkage::Cxx
        } else {
            LanguageLinkage::None
        }
    }

    /// True if the function or variable `d` has C language linkage
    /// ([dcl.link]/4-6; clang `getDeclLanguageLinkage`, `isExternC`): its
    /// first declaration is lexically inside an `extern "C"` linkage
    /// specification, through enclosing functions and classes
    /// ([`Ast::in_extern_c_context`]: a block-scope `extern` declaration,
    /// or a friend declared in a class, in an `extern "C"` block), and it
    /// has external linkage. A class member has C++ language linkage, and
    /// so has a friend function with a trailing requires-clause
    /// ([dcl.link]/5); an entity with internal linkage (`extern "C" {
    /// static int x; }`, a `const` variable in a braced specification) or
    /// a local variable has none, and is mangled (`_ZL1x`). A function or
    /// variable in an unnamed namespace that is first declared in an
    /// `extern "C"` context keeps C language linkage, as in clang
    /// (`getLVForNamespaceScopeDecl`). In C every function and variable
    /// with linkage has it. Meant for functions and variables (callers
    /// ask only for those); [`Ast::language_linkage`] filters the kind.
    pub fn is_extern_c(&self, d: DeclId) -> bool {
        let first = self.first(d);
        let n = self.decls.get(first);
        // In C every entity with external linkage has C language linkage
        // (clang `getDeclLanguageLinkage`): a local variable has none unless
        // it is a block-scope `extern` declaration.
        if self.lang_c {
            if !matches!(n.kind(), DeclKind::Function | DeclKind::Var) {
                return false;
            }
            let local_var = n.kind() == DeclKind::Var
                && self.in_function(first)
                && self.decls.var(first).is_none_or(|v| v.spec.storage() != VarStorage::Extern);
            return !local_var && !self.internal_by_storage(first);
        }
        let Some(c) = n.ctx() else { return false };
        let ck = self.decls.get(c).kind();
        if is_record_kind(ck) {
            return false;
        }
        if is_function_kind(ck)
            && n.kind() != DeclKind::Function
            && self.decls.var(first).is_none_or(|v| v.spec.storage() != VarStorage::Extern)
        {
            return false;
        }
        if !self.in_extern_c_context(first) {
            return false;
        }
        // [dcl.link]/5: a member-like constrained friend (whose semantic
        // context is the namespace) has C++ language linkage.
        if is_function_kind(n.kind())
            && self.templates.trailing_requires.contains(first)
            && self
                .decls
                .lexical_ctx(first)
                .is_some_and(|l| is_record_kind(self.decls.get(l).kind()))
        {
            return false;
        }
        !self.extern_c_internal(first)
    }

    /// Whether namespace-scope or block-scope `extern` function or
    /// variable `first` (a first declaration, in an `extern "C"`
    /// context) has internal linkage, which takes away its language
    /// linkage: `static`, `const`, `internal_linkage`, or an unnamed
    /// namespace that the `extern "C"` exception does not cover.
    fn extern_c_internal(&self, first: DeclId) -> bool {
        if self.internal_by_storage(first) || self.has_internal_linkage_attr(first) {
            return true;
        }
        self.in_anonymous_namespace(first) && !self.extern_c_escapes_unnamed_namespace(first)
    }

    /// Whether the function or variable `first` (a first declaration),
    /// whose target scope is a namespace (a namespace-scope declaration or
    /// a block-scope function or `extern` declaration,
    /// [dcl.meaning.general]/3.5), is first declared in an `extern "C"`
    /// context and so keeps external linkage and C language linkage in an
    /// unnamed namespace, as in clang (`getLVForNamespaceScopeDecl`,
    /// `getLVForLocalDecl`: "not justified by the standard wording", kept
    /// from the model before CWG 1113). Kiln follows clang so that such a
    /// declaration is one entity with a global `extern "C"` declaration of
    /// the same name (as sema treats it) and keeps clang's C symbol; GCC
    /// 16.1 gives it internal linkage (spec/ast.md §4.5).
    pub fn extern_c_escapes_unnamed_namespace(&self, first: DeclId) -> bool {
        matches!(self.decls.get(first).kind(), DeclKind::Function | DeclKind::Var)
            && (self.is_file_context(first) || self.is_block_scope_extern(first))
            && self.in_extern_c_context(first)
    }

    /// Whether `d` is a block-scope function declaration or a block-scope
    /// `extern` variable declaration ([basic.link]/6): its semantic
    /// context is a function and its target scope the innermost enclosing
    /// namespace scope ([dcl.meaning.general]/3.5). Recognized by its
    /// shape: `DeclMisc::local_extern` has no writer.
    pub fn is_block_scope_extern(&self, d: DeclId) -> bool {
        let Some(c) = self.semantic_parent(d) else { return false };
        if !is_function_kind(self.decls.get(c).kind()) {
            return false;
        }
        let n = self.decls.get(d);
        n.misc().local_extern()
            || match n.kind() {
                DeclKind::Function => true,
                DeclKind::Var => {
                    self.decls.var(d).is_some_and(|v| v.spec.storage() == VarStorage::Extern)
                }
                _ => false,
            }
    }

    /// True if `d` is lexically inside an `extern "C"` linkage
    /// specification, the innermost one deciding, through any enclosing
    /// namespaces, functions and classes (clang `isInExternCContext`).
    pub fn in_extern_c_context(&self, d: DeclId) -> bool {
        let mut c = self.decls.lexical_ctx(d);
        for _ in 0..10_000 {
            let Some(ctx) = c else { return false };
            match self.decls.get(ctx).kind() {
                DeclKind::LinkageSpec => {
                    return self
                        .decls
                        .scope(ctx)
                        .is_some_and(|s| s.linkage_lang() == Some(LinkageLang::C));
                }
                DeclKind::TranslationUnit => return false,
                _ => {}
            }
            c = self.decls.lexical_ctx(ctx);
        }
        false
    }

    /// True if the namespace-scope function or variable `d` has internal
    /// linkage by its own declaration ([basic.link]/3), as the symbol's
    /// linkage counts it: `static`, `internal_linkage`, or a
    /// non-`extern`/non-`inline` non-volatile `const` variable (not in C,
    /// not attached to a named module, not directly in a braceless
    /// linkage specification, not a variable template specialization).
    pub fn internal_by_storage(&self, d: DeclId) -> bool {
        let first = self.first(d);
        let n = self.decls.get(first);
        if !self.is_file_context(first) {
            return false;
        }
        // clang `internal_linkage` (a class's too: clang
        // `isInternalLinkageDecl` mangles it with `L`).
        if self.has_internal_linkage_attr(first) {
            return true;
        }
        match n.kind() {
            DeclKind::Function => {
                self.decls.function(first).is_some_and(|f| f.spec.storage() == FnStorage::Static)
            }
            DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                let Some(v) = self.decls.var(first) else { return false };
                if v.spec.storage() == VarStorage::Static {
                    return true;
                }
                let q = self.types.canonical(n.ty().unwrap_or(QualType::INT));
                // [basic.link]/3.2: only a non-volatile `const` type gives
                // internal linkage (`const volatile int cv = 1;` is
                // external). P2788: a `const` variable attached to a named
                // module has module (or, exported, external) linkage. In C
                // a file-scope `const` object has external linkage
                // ([C17 6.2.2]/5).
                !self.lang_c
                    && self.const_non_volatile(q)
                    && !v.spec.is_inline()
                    && (!self.modules.active || self.module_attachment(first).is_none())
                    && v.spec.storage() != VarStorage::Extern
                    && !self.decls.is_single_line_linkage(first)
                    && !matches!(v.templ.get(), Some((TemplLinkKind::Specialization, _)))
            }
            _ => false,
        }
    }

    /// Whether canonical type `q` is const-qualified and not volatile
    /// ([basic.link]/3.2), the qualifiers of an array being those of its
    /// element type ([basic.type.qualifier]/3).
    fn const_non_volatile(&self, q: QualType) -> bool {
        let mut q = q;
        let mut quals = self.types.effective_quals(q);
        while let Some(e) = self.types.element(q) {
            q = self.types.canonical(e);
            quals |= self.types.effective_quals(q);
        }
        quals.is_const() && !quals.is_volatile()
    }

    /// True if the semantic context of `d` is a namespace (or the
    /// translation unit), looking through linkage specifications and
    /// `export` declarations.
    fn is_file_context(&self, d: DeclId) -> bool {
        let mut c = self.decls.get(d).ctx();
        while let Some(ctx) = c {
            match self.decls.get(ctx).kind() {
                DeclKind::TranslationUnit | DeclKind::Namespace => return true,
                DeclKind::LinkageSpec | DeclKind::Export => c = self.decls.get(ctx).ctx(),
                _ => return false,
            }
        }
        true
    }

    /// True if some semantic context of `d` is a function.
    fn in_function(&self, d: DeclId) -> bool {
        let mut c = self.decls.get(d).ctx();
        for _ in 0..MAX_CTX {
            let Some(ctx) = c else { return false };
            if is_function_kind(self.decls.get(ctx).kind()) {
                return true;
            }
            c = self.decls.get(ctx).ctx();
        }
        false
    }

    /// True if some enclosing namespace of `d` is unnamed.
    pub fn in_anonymous_namespace(&self, d: DeclId) -> bool {
        let mut c = self.decls.get(d).ctx();
        for _ in 0..MAX_CTX {
            let Some(x) = c else { return false };
            if self.is_anonymous_namespace(x) {
                return true;
            }
            c = self.decls.get(x).ctx();
        }
        false
    }

    /// True if `ns` is an unnamed namespace.
    pub fn is_anonymous_namespace(&self, ns: DeclId) -> bool {
        self.decls.namespace(ns).is_some_and(|n| n.flags & NamespaceData::ANONYMOUS != 0)
    }

    /// The linkage of the name of declaration `d` by the language rule
    /// ([basic.link]/3-4), not the symbol's: a variable, function, named
    /// class or enumeration (or one with a typedef name for linkage
    /// purposes), template or namespace; [`Linkage::None`] for anything
    /// else (a type alias, a namespace alias, a data member, an
    /// enumerator, a parameter, a deduction guide, a closure type). A
    /// local entity has none, whatever its function; a block-scope
    /// function or `extern` declaration has the linkage of a member of
    /// its innermost enclosing namespace ([basic.link]/6: internal in an
    /// unnamed namespace, else external, or its first declaration's); a
    /// function or variable first declared in an `extern "C"` context
    /// is external even in an unnamed namespace, as in clang
    /// ([`Ast::extern_c_escapes_unnamed_namespace`]); a member takes its
    /// class's linkage. A namespace is internal when it is unnamed or in
    /// an unnamed one, else external.
    ///
    /// For an explicit specialization, partial specialization, or
    /// instantiation of a function, class, or variable template (WP-3899),
    /// the linkage is the weaker of the template's own linkage and the
    /// linkage of every entity its template arguments name (recursively
    /// through compound types, packs, nested specializations, template
    /// template arguments, pointer/reference/class NTTPs, and closure
    /// types / local classes); a TU-local argument weakens the
    /// specialization to [`Linkage::Internal`].
    pub fn linkage(&self, d: DeclId) -> Linkage {
        if self.decls.get(d).kind() == DeclKind::Namespace {
            let internal = self.is_anonymous_namespace(d) || self.in_anonymous_namespace(d);
            return if internal { Linkage::Internal } else { Linkage::External };
        }
        LinkageWalk::new(self).decl_linkage(d, 0)
    }

    /// Whether declaration `d` designates a TU-local entity
    /// ([basic.link]/14-15, spec/ast.md §4.5 / §29, WP-3899):
    ///
    /// - an entity (type, function, variable, template, concept, or
    ///   namespace) with internal linkage, or a template parameter object
    ///   whose type or value names a TU-local entity;
    /// - a specialization or partial specialization of a TU-local template
    ///   or naming a TU-local template argument (recursively through
    ///   compound types, packs, nested specializations, template template
    ///   arguments, NTTPs, and closure/local types);
    /// - a namespace-scope unnamed class or enumeration without a typedef
    ///   name for linkage purposes, a local class/enum or static local
    ///   variable of a non-inline non-instantiated or TU-local function,
    ///   an automatic local variable, or a lambda closure type associated
    ///   with a TU-local context or variable (not one owned by an external
    ///   inline variable or external inline/instantiated function);
    /// - a non-`extern "C"` namespace-scope or class-member function or
    ///   variable whose declared type names a TU-local entity.
    ///
    /// Declarations that do not name a TU-local entity (type aliases,
    /// non-static data members, enumerators, parameters, using
    /// declarations, etc.) answer `false`.
    pub fn is_tu_local(&self, d: DeclId) -> bool {
        let d = self.first(d);
        let k = self.decls.get(d).kind();
        match k {
            DeclKind::Namespace => self.linkage(d) == Linkage::Internal,
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Enum => LinkageWalk::new(self).tag_arg_linkage(d) == Linkage::Internal,
            DeclKind::Var
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization => {
                if self.is_block_scope_extern(d) {
                    LinkageWalk::new(self).entity_ref_linkage(d) == Linkage::Internal
                } else if self.is_static_local(d) {
                    self.enclosing_fn(d).is_none_or(|f| {
                        LinkageWalk::new(self).local_owner_linkage(f) == Linkage::Internal
                    })
                } else if self.is_function_local(d) {
                    true
                } else {
                    LinkageWalk::new(self).entity_ref_linkage(d) == Linkage::Internal
                }
            }
            DeclKind::TemplateParamObject
            | DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept => {
                LinkageWalk::new(self).entity_ref_linkage(d) == Linkage::Internal
            }
            k if is_function_kind(k) => {
                LinkageWalk::new(self).entity_ref_linkage(d) == Linkage::Internal
            }
            _ => false,
        }
    }

    /// The innermost enclosing function of `d`, if any.
    fn enclosing_fn(&self, d: DeclId) -> Option<DeclId> {
        let mut c = self.decls.get(d).ctx();
        for _ in 0..MAX_CTX {
            let x = c?;
            if is_function_kind(self.decls.get(x).kind()) {
                return Some(x);
            }
            c = self.decls.get(x).ctx();
        }
        None
    }

    /// [basic.link]/3-4 for `d` (first declaration) at namespace scope.
    fn namespace_scope_linkage(&self, d: DeclId) -> Linkage {
        // [basic.link]/4: a member of an unnamed namespace is internal,
        // except a function or variable first declared in an `extern "C"`
        // context, which is external as in clang (see
        // `extern_c_escapes_unnamed_namespace`).
        if (self.in_anonymous_namespace(d) && !self.extern_c_escapes_unnamed_namespace(d))
            || self.has_internal_linkage_attr(d)
            || self.internal_by_declaration(d)
        {
            return Linkage::Internal;
        }
        if self.modules.active && self.module_attachment(d).is_some() && !self.is_exported(d) {
            return Linkage::Module;
        }
        Linkage::External
    }

    /// [basic.link]/3: a `static` variable, function or template thereof,
    /// or a non-template non-volatile `const` variable that is neither
    /// `inline`, `extern`, attached to a named module, nor of C language
    /// linkage.
    fn internal_by_declaration(&self, d: DeclId) -> bool {
        let kind = self.decls.get(d).kind();
        let templated = matches!(kind, DeclKind::FunctionTemplate | DeclKind::VarTemplate);
        let pattern = if templated {
            match self.template_info(d).and_then(|i| i.pattern) {
                Some(p) => p,
                None => return false,
            }
        } else {
            d
        };
        let p = self.first(pattern);
        match self.decls.get(p).kind() {
            fk if fk.is_function() => {
                self.decls.function(p).is_some_and(|f| f.spec.storage() == FnStorage::Static)
            }
            vk @ (DeclKind::Var | DeclKind::VarTemplateSpecialization) => {
                let Some(var) = self.decls.var(p) else { return false };
                if var.spec.storage() == VarStorage::Static {
                    return true;
                }
                if vk != DeclKind::Var || templated {
                    return false;
                }
                let ty = self.decls.get(p).ty().unwrap_or(QualType::ERROR);
                let ty = self.types.canonical(ty);
                let mut elem = ty;
                while let Some(x) = self.types.element(elem) {
                    elem = self.types.canonical(x);
                }
                let q = self.types.effective_quals(elem);
                let exported = q.is_volatile()
                    || var.spec.is_inline()
                    || var.spec.storage() == VarStorage::Extern
                    || (self.modules.active && self.module_attachment(p).is_some())
                    || self.is_extern_c(p);
                q.is_const() && !exported
            }
            _ => false,
        }
    }

    /// Whether `d` is declared in an `export` declaration (any lexical
    /// enclosing one).
    fn is_exported(&self, d: DeclId) -> bool {
        let mut c = self.decls.lexical_ctx(d);
        for _ in 0..MAX_CTX {
            let Some(x) = c else { return false };
            if self.decls.get(x).kind() == DeclKind::Export {
                return true;
            }
            c = self.decls.lexical_ctx(x);
        }
        false
    }

    /// The semantic context of `d`, looking through linkage
    /// specifications and `export` declarations.
    pub fn semantic_parent(&self, d: DeclId) -> Option<DeclId> {
        let mut c = self.decls.get(d).ctx()?;
        for _ in 0..MAX_CTX {
            match self.decls.get(c).kind() {
                DeclKind::LinkageSpec | DeclKind::Export => c = self.decls.get(c).ctx()?,
                _ => return Some(c),
            }
        }
        None
    }
}

/// Memoized recursive linkage and TU-locality walk over types, template
/// argument lists, constant values, and declarations (WP-3899).
///
/// Memoization prevents exponential blowup on shared DAGs of nested template
/// specializations (e.g. `A9 = F<A8, A8, ...>`) and breaks any self-referential
/// cycle safely.
struct LinkageWalk<'a> {
    ast: &'a Ast,
    type_memo: FxHashMap<QualType, Linkage>,
    tag_memo: FxHashMap<DeclId, Linkage>,
    ent_memo: FxHashMap<DeclId, Linkage>,
}

impl<'a> LinkageWalk<'a> {
    fn new(ast: &'a Ast) -> Self {
        Self {
            ast,
            type_memo: FxHashMap::default(),
            tag_memo: FxHashMap::default(),
            ent_memo: FxHashMap::default(),
        }
    }

    /// [basic.link]/3-4 for declaration `d` (not a namespace), weakened by
    /// template and template-argument linkage for specializations and partial
    /// specializations.
    fn decl_linkage(&mut self, d: DeclId, depth: usize) -> Linkage {
        let ast = self.ast;
        let d = ast.first(d);
        let k = ast.decls.get(d).kind();
        let entity = match k {
            DeclKind::Var
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept => true,
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Enum => {
                // An unnamed class or enumeration without a typedef name
                // for linkage purposes has none, a closure type included
                // ([basic.link]/4.3-4.4; GCC 16.1 gives a namespace-scope
                // lambda's closure type linkage).
                ast.closure_lambda(d).is_none()
                    && (!ast.decls.get(d).name().is_empty()
                        || ast.decls.typedef_for_anon(d).is_some())
            }
            DeclKind::CXXDeductionGuide => false,
            k => k.is_function(),
        };
        if !entity || depth > MAX_CTX {
            return Linkage::None;
        }
        let Some(c) = ast.semantic_parent(d) else { return Linkage::None };
        let base = match ast.decls.get(c).kind() {
            // [basic.link]/6: a block-scope function declaration or
            // `extern` variable whose first declaration it is (a prior
            // declaration would be `first` and decide) declares a member
            // of the innermost enclosing namespace ([dcl.meaning.general]/3.5),
            // so [basic.link]/4 gives it that namespace's linkage:
            // internal in an unnamed namespace (unless first declared in
            // an `extern "C"` context, as in clang), else external (its
            // function's own linkage does not matter: `static void g() {
            // extern int v; }` declares an external `v`). A declaration
            // attached to a named module is ill-formed, so none is module.
            k if k.is_function() => {
                if !ast.is_block_scope_extern(d) {
                    Linkage::None
                } else if ast.in_anonymous_namespace(d)
                    && !ast.extern_c_escapes_unnamed_namespace(d)
                {
                    Linkage::Internal
                } else {
                    Linkage::External
                }
            }
            // [basic.link]/4: a member takes its class's linkage.
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => {
                let cls = self.decl_linkage(c, depth + 1);
                if cls != Linkage::None && ast.has_internal_linkage_attr(d) {
                    Linkage::Internal
                } else {
                    cls
                }
            }
            DeclKind::TranslationUnit | DeclKind::Namespace => ast.namespace_scope_linkage(d),
            _ => Linkage::None,
        };
        if base == Linkage::None {
            return Linkage::None;
        }
        if let Some((_, s)) = ast.spec_info(d) {
            let tmpl = self.decl_linkage(s.template, depth + 1);
            let mut l = weaker(base, if tmpl == Linkage::None { Linkage::Internal } else { tmpl });
            l = weaker(l, self.args_linkage(s.args));
            return l;
        }
        if let Some((_, p)) = ast.partial_spec_info(d) {
            let tmpl = self.decl_linkage(p.template, depth + 1);
            let mut l = weaker(base, if tmpl == Linkage::None { Linkage::Internal } else { tmpl });
            l = weaker(l, self.args_linkage(p.args));
            return l;
        }
        base
    }

    /// Weakest linkage named by template argument list `list`
    /// (`Internal`, `Module`, or `External`).
    fn args_linkage(&mut self, list: ArgListId) -> Linkage {
        let ast = self.ast;
        let mut l = Linkage::External;
        for a in ast.types.args(list) {
            let al = match a.view() {
                ArgView::Type(q) => self.type_arg_linkage(q),
                ArgView::Value { ty, value } => {
                    weaker(self.type_arg_linkage(ty), self.value_linkage(value))
                }
                ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                    self.template_name_linkage(n)
                }
                ArgView::Pack(p) => self.args_linkage(p),
                ArgView::Null | ArgView::Expr { .. } | ArgView::Profile(_) => Linkage::External,
            };
            l = weaker(l, al);
            if l == Linkage::Internal {
                return Linkage::Internal;
            }
        }
        l
    }

    fn template_name_linkage(&mut self, n: TemplateNameId) -> Linkage {
        let ast = self.ast;
        match ast.types.template_name_view(ast.types.canonical_template_name(n)) {
            TemplateName::Template(t) => self.entity_ref_linkage(t),
            _ => Linkage::External,
        }
    }

    /// Weakest linkage named by type `q` (`Internal`, `Module`, or `External`).
    fn type_arg_linkage(&mut self, q: QualType) -> Linkage {
        let ast = self.ast;
        let t = ast.types.canonical(q);
        let view = ast.types.canonical_view(t);
        match view {
            TypeView::Pointer(p)
            | TypeView::LValueRef(p)
            | TypeView::RValueRef(p)
            | TypeView::Complex(p)
            | TypeView::Atomic(p) => return self.type_arg_linkage(p),
            TypeView::ConstantArray(_)
            | TypeView::IncompleteArray(_)
            | TypeView::VariableArray { .. }
            | TypeView::Vector { .. } => {
                return ast
                    .types
                    .element(t)
                    .map_or(Linkage::External, |e| self.type_arg_linkage(e));
            }
            TypeView::MemberPointer { .. }
            | TypeView::Function(_)
            | TypeView::Record(_)
            | TypeView::Enum(_) => {}
            _ => return Linkage::External,
        }
        if let Some(&r) = self.type_memo.get(&t) {
            return r;
        }
        self.type_memo.insert(t, Linkage::External);
        let r = match view {
            TypeView::MemberPointer { pointee, class } => weaker(
                self.type_arg_linkage(QualType::unqual(class)),
                self.type_arg_linkage(pointee),
            ),
            TypeView::Function(p) => {
                let mut l = self.type_arg_linkage(p.ret());
                for &x in ast.types.params(&p) {
                    l = weaker(l, self.type_arg_linkage(x));
                    if l == Linkage::Internal {
                        break;
                    }
                }
                l
            }
            TypeView::Record(d) | TypeView::Enum(d) => self.tag_arg_linkage(d),
            _ => Linkage::External,
        };
        self.type_memo.insert(t, r);
        r
    }

    /// Linkage of class or enumeration `d` as a template argument or TU-local
    /// check (`Internal`, `Module`, or `External`).
    fn tag_arg_linkage(&mut self, d: DeclId) -> Linkage {
        let ast = self.ast;
        let d = ast.first(d);
        if let Some(&r) = self.tag_memo.get(&d) {
            return r;
        }
        self.tag_memo.insert(d, Linkage::External);
        let r = self.compute_tag_arg_linkage(d);
        self.tag_memo.insert(d, r);
        r
    }

    fn compute_tag_arg_linkage(&mut self, d: DeclId) -> Linkage {
        let ast = self.ast;
        if let Some(l) = ast.closure_lambda(d) {
            let m = ast.exprs.lambdas.get(l).mangling;
            if m.number == 0 {
                return Linkage::Internal;
            }
            if let Some(c) = m.context {
                let ck = ast.decls.get(c).kind();
                if matches!(
                    ck,
                    DeclKind::Var
                        | DeclKind::VarTemplateSpecialization
                        | DeclKind::VarTemplatePartialSpecialization
                ) {
                    return self.var_declared_linkage_for_closure(c);
                }
                if is_function_kind(ck) {
                    return if ast
                        .semantic_parent(d)
                        .is_some_and(|p| is_function_kind(ast.decls.get(p).kind()))
                    {
                        self.local_owner_linkage(c)
                    } else {
                        self.entity_ref_linkage(c)
                    };
                }
                if is_record_kind(ck) {
                    return self.tag_arg_linkage(c);
                }
                if ck == DeclKind::Field
                    && let Some(cls) = ast.semantic_parent(c)
                    && is_record_kind(ast.decls.get(cls).kind())
                {
                    return self.tag_arg_linkage(cls);
                }
                return self.entity_ref_linkage(c);
            }
            // Numbered closure without a context decl (e.g. default template
            // arg at file scope, or inside a function/class).
            return match ast.semantic_parent(d) {
                Some(f) if is_function_kind(ast.decls.get(f).kind()) => self.local_owner_linkage(f),
                Some(r) if is_record_kind(ast.decls.get(r).kind()) => self.tag_arg_linkage(r),
                _ => Linkage::Internal,
            };
        }

        if ast.in_anonymous_namespace(d) || ast.has_internal_linkage_attr(d) {
            return Linkage::Internal;
        }
        let mut l = match ast.semantic_parent(d) {
            Some(f) if is_function_kind(ast.decls.get(f).kind()) => self.local_owner_linkage(f),
            Some(r) if is_record_kind(ast.decls.get(r).kind()) => self.tag_arg_linkage(r),
            Some(c)
                if matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::TranslationUnit | DeclKind::Namespace
                ) =>
            {
                if ast.decls.get(d).name().is_empty() && ast.decls.typedef_for_anon(d).is_none() {
                    Linkage::Internal
                } else if ast.modules.active
                    && ast.module_attachment(d).is_some()
                    && !ast.is_exported(d)
                {
                    Linkage::Module
                } else {
                    Linkage::External
                }
            }
            _ => Linkage::Internal,
        };
        if l == Linkage::Internal {
            return Linkage::Internal;
        }
        if let Some((_, s)) = ast.spec_info(d) {
            l = weaker(l, self.entity_ref_linkage(s.template));
            l = weaker(l, self.args_linkage(s.args));
        } else if let Some((_, p)) = ast.partial_spec_info(d) {
            l = weaker(l, self.entity_ref_linkage(p.template));
            l = weaker(l, self.args_linkage(p.args));
        }
        l
    }

    /// Declared linkage of variable `v` that owns a lambda closure (ignoring
    /// `v`'s own type, which is the closure itself; clang `IgnoreVarTypeLinkage`).
    fn var_declared_linkage_for_closure(&mut self, v: DeclId) -> Linkage {
        let ast = self.ast;
        let v = ast.first(v);
        if ast.in_anonymous_namespace(v) && !ast.extern_c_escapes_unnamed_namespace(v) {
            return Linkage::Internal;
        }
        if ast.has_internal_linkage_attr(v) || ast.internal_by_declaration(v) {
            return Linkage::Internal;
        }
        let mut l = match ast.semantic_parent(v) {
            Some(f) if is_function_kind(ast.decls.get(f).kind()) => {
                if ast.is_static_local(v) {
                    self.local_owner_linkage(f)
                } else if ast.is_block_scope_extern(v) {
                    Linkage::External
                } else {
                    Linkage::Internal
                }
            }
            Some(r) if is_record_kind(ast.decls.get(r).kind()) => self.tag_arg_linkage(r),
            Some(c)
                if matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::TranslationUnit | DeclKind::Namespace
                ) =>
            {
                if ast.modules.active && ast.module_attachment(v).is_some() && !ast.is_exported(v) {
                    Linkage::Module
                } else {
                    Linkage::External
                }
            }
            _ => Linkage::Internal,
        };
        if let Some((_, s)) = ast.spec_info(v) {
            l = weaker(l, self.entity_ref_linkage(s.template));
            l = weaker(l, self.args_linkage(s.args));
        }
        l
    }

    /// Effective linkage of a local entity (local class, closure, static local)
    /// inside function `f`: shares `f`'s linkage only if `f` is inline or a
    /// template instantiation, else `Internal`.
    fn local_owner_linkage(&mut self, f: DeclId) -> Linkage {
        let f = self.ast.first(f);
        if !fn_shares_local_linkage(self.ast, f) {
            return Linkage::Internal;
        }
        self.entity_ref_linkage(f)
    }

    /// Linkage of entity `d` when named by a template argument (NTTP, template
    /// template argument) or checked for TU-locality (`Internal`, `Module`, or
    /// `External`).
    fn entity_ref_linkage(&mut self, d: DeclId) -> Linkage {
        let ast = self.ast;
        let d = ast.first(d);
        if let Some(&r) = self.ent_memo.get(&d) {
            return r;
        }
        self.ent_memo.insert(d, Linkage::External);
        let r = self.compute_entity_ref_linkage(d);
        self.ent_memo.insert(d, r);
        r
    }

    fn compute_entity_ref_linkage(&mut self, decl: DeclId) -> Linkage {
        let ast = self.ast;
        let node = ast.decls.get(decl);
        let kind = node.kind();
        match kind {
            DeclKind::TemplateParamObject => {
                let ty = node.ty().map_or(Linkage::External, |t| self.type_arg_linkage(t));
                let val = ast
                    .templates
                    .param_object_value(decl)
                    .map_or(Linkage::External, |v| self.value_linkage(v));
                return weaker(ty, val);
            }
            DeclKind::Namespace => return ast.linkage(decl),
            DeclKind::Field | DeclKind::EnumConstant => {
                return match ast.semantic_parent(decl) {
                    Some(parent)
                        if is_record_kind(ast.decls.get(parent).kind())
                            || ast.decls.get(parent).kind() == DeclKind::Enum =>
                    {
                        self.tag_arg_linkage(parent)
                    }
                    _ => Linkage::Internal,
                };
            }
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Enum => return self.tag_arg_linkage(decl),
            _ => {}
        }

        let mut link = self.decl_linkage(decl, 0);
        if link == Linkage::None {
            return match ast.semantic_parent(decl) {
                Some(rec) if is_record_kind(ast.decls.get(rec).kind()) => self.tag_arg_linkage(rec),
                Some(func)
                    if is_function_kind(ast.decls.get(func).kind())
                        && ast.is_static_local(decl) =>
                {
                    self.local_owner_linkage(func)
                }
                _ => Linkage::Internal,
            };
        }
        if link == Linkage::Internal {
            return Linkage::Internal;
        }
        if !ast.is_extern_c(decl) {
            let member = ast
                .semantic_parent(decl)
                .is_some_and(|parent| is_record_kind(ast.decls.get(parent).kind()));
            if member || ast.is_file_context(decl) {
                if matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization)
                    && let Some(ty) = node.ty()
                {
                    link = weaker(link, self.type_arg_linkage(ty));
                } else if is_function_kind(kind)
                    && let Some(ty) = node.ty()
                {
                    link = weaker(link, self.fn_type_linkage(decl, ty));
                }
            }
        }
        link
    }

    /// Linkage of function `f`'s declared type: its parameter types and (unless
    /// return-type deduced from a placeholder) its return type.
    fn fn_type_linkage(&mut self, f: DeclId, ty: QualType) -> Linkage {
        let ast = self.ast;
        let TypeView::Function(p) = ast.types.canonical_view(ast.types.canonical(ty)) else {
            return Linkage::External;
        };
        let deduced = ast
            .redecls_of(f)
            .any(|r| ast.decls.function(r).is_some_and(|x| x.spec.return_deduced()));
        let mut l = if deduced { Linkage::External } else { self.type_arg_linkage(p.ret()) };
        if l == Linkage::Internal {
            return Linkage::Internal;
        }
        for &x in ast.types.params(&p) {
            l = weaker(l, self.type_arg_linkage(x));
            if l == Linkage::Internal {
                break;
            }
        }
        l
    }

    /// Weakest linkage named by constant value `value` (recursively through
    /// pointers, references, member pointers, reflections, and aggregate
    /// relocations).
    fn value_linkage(&mut self, value: ConstValueId) -> Linkage {
        let ast = self.ast;
        match ast.consts.get(value) {
            ConstValue::Scalar(Scalar::Pointer { base, .. }) => match base {
                PtrBase::Decl(d) | PtrBase::Function(d) => self.entity_ref_linkage(d),
                PtrBase::Temporary(t) => ast
                    .decls
                    .lifetime_extended(t)
                    .map_or(Linkage::External, |l| self.entity_ref_linkage(l.extending)),
                PtrBase::TypeInfo(t) => self.type_arg_linkage(t),
                PtrBase::StringLit { .. }
                | PtrBase::Const(_)
                | PtrBase::Label { .. }
                | PtrBase::LabelDiff { .. }
                | PtrBase::Absolute => Linkage::Internal,
            },
            ConstValue::Scalar(Scalar::MemberPtr { member, .. }) => self.entity_ref_linkage(member),
            ConstValue::Scalar(Scalar::Reflection { id, .. }) => match ast.reflections.get(id) {
                Reflectee::Null | Reflectee::DataMemberSpec(_) => Linkage::External,
                Reflectee::Type(q) => self.type_arg_linkage(q),
                Reflectee::Decl(d) => self.entity_ref_linkage(d),
                Reflectee::Namespace(d) => ast.linkage(d),
                Reflectee::NamespaceAlias(_) | Reflectee::Annotation(_) => Linkage::Internal,
                Reflectee::Template(n) => self.template_name_linkage(n),
                Reflectee::Value(v) | Reflectee::Object(v) => self.value_linkage(v),
                Reflectee::BaseSpec(d, _) => self.tag_arg_linkage(d),
                Reflectee::FnParam(f, _) => self.entity_ref_linkage(f),
            },
            ConstValue::Scalar(_) => Linkage::External,
            ConstValue::Aggregate(img) => {
                let mut l = Linkage::External;
                for r in img.relocs {
                    l = weaker(l, self.value_linkage(r.value));
                    if l == Linkage::Internal {
                        break;
                    }
                }
                l
            }
        }
    }
}

/// True if local entities inside function `f` take `f`'s linkage (clang
/// `getLVForLocalDecl`): `f` is inline/constexpr or a template instantiation.
fn fn_shares_local_linkage(ast: &Ast, f: DeclId) -> bool {
    let first = ast.first(f);
    let inlined = ast.redecls_of(first).any(|r| {
        ast.decls.function(r).is_some_and(|x| {
            x.spec.is_inline()
                || x.spec.implicit_inline()
                || x.spec.constexpr_kind() != ConstexprKind::None
        })
    });
    if inlined {
        return true;
    }
    match ast.templ_link(first).get() {
        Some((TemplLinkKind::MemberOfSpecialization, i)) => {
            ast.templates.member_spec(i).is_some_and(|m| m.kind != SpecKind::ExplicitSpecialization)
        }
        Some((TemplLinkKind::Specialization, _)) => ast.spec_info(first).is_some_and(|(_, s)| {
            matches!(
                s.kind,
                SpecKind::ImplicitInstantiation
                    | SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            )
        }),
        _ => false,
    }
}
