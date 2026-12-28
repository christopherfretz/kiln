//! Linkage ([basic.link]), TU-locality ([basic.link]/15-16), and language
//! linkage ([dcl.link]) of a declaration (spec/ast.md §4.5, §29.4, WP-2025,
//! WP-3899).
//!
//! Four computations live here so that every client asks the same one:
//!
//! - [`Ast::formal_linkage`], the language rule of [basic.link]/3-6 (no
//!   declared-type or template-argument weakening), which reflection's
//!   `has_*_linkage` queries and sema's redeclaration / module-exposure
//!   checks read;
//! - [`Ast::linkage`], the effective / symbol linkage (clang
//!   `NamedDecl::getLinkageInternal`), which weakens specializations by their
//!   template and template arguments and weakens non-`extern "C"` functions
//!   and variables by their declared type, agreeing with
//!   `kiln_abi::mangle::is_internal_symbol` and LLVM IR linkage;
//! - [`Ast::is_tu_local`], the standard [basic.link]/15-16 TU-locality rule
//!   built bullet by bullet independently of [`Ast::linkage`], returning
//!   `Option<bool>` (`None` when undecidable, e.g. a cycle, an unpopulated
//!   `DataMemberSpec`, or a dependent expression);
//! - [`Ast::is_extern_c`] and [`Ast::language_linkage`], C/C++ language
//!   linkage ([dcl.link]).

use kiln_source::fx::FxHashMap;

use crate::Ast;
use crate::consts::{ConstValue, PtrBase, Scalar};
use crate::decl::{
    ConstexprKind, DeclFlags, DeclKind, FnStorage, FriendKind, LinkageLang, NamespaceData,
    ParamData, ScopeData, TemplLinkKind, VarStorage,
};
use crate::ids::{
    ArgListId, ConstValueId, DeclId, LambdaId, QualType, RawId, ReflectionId, TemplateNameId,
};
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

/// Three-valued OR for [`Ast::is_tu_local`]: `Some(true)` dominates `None`
/// dominates `Some(false)`.
const fn opt_or(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (None, _) | (_, None) => None,
        (Some(false), Some(false)) => Some(false),
    }
}

/// Cycle-safe memoization cell: an `InProgress` hit marks the active walk as
/// having depended on a cycle, so no intermediate value computed while
/// unwinding a cycle is permanently cached.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Memo<T> {
    InProgress,
    Done(T),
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

/// Verbatim language-linkage record for a declaration ([dcl.link]/1-7).
///
/// Computed directly from the finished [`Ast`] without re-parsing source text.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LanguageLinkageRecord {
    /// Effective language linkage of the entity ([dcl.link]/1, /4-6).
    pub linkage: LanguageLinkage,
    /// Language of the innermost lexically enclosing `extern "..."`
    /// linkage-specification on this declaration, if any ([dcl.link]/4).
    pub lexical_spec: Option<LinkageLang>,
    /// Declaration ID of that innermost lexically enclosing `LinkageSpec`
    /// (`DeclKind::LinkageSpec`), if any.
    pub linkage_spec: Option<DeclId>,
    /// True when `linkage_spec` is a single-declaration braceless
    /// specification (`extern "C" int f();`, [dcl.link]/7) rather than a
    /// braced block (`extern "C" { ... }`).
    pub braceless: bool,
    /// True when this declaration and every redeclaration in its
    /// redeclaration chain individually carry C language linkage
    /// ([dcl.link]/4-7): each is a non-template, non-member, namespace-scope
    /// function or variable with external linkage lexically inside an
    /// `extern "C"` specification.
    pub all_redecls_c_linkage: bool,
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
    /// ([`Ast::formal_linkage`]), [`LanguageLinkage::None`] for everything
    /// else: types, namespaces, templates (their pattern has the linkage),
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
        let linkage = self.formal_linkage(d);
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

    /// The innermost `extern "..."` linkage specification lexically enclosing
    /// `d` ([dcl.link]/4), returning `(linkage_spec_decl, lang, braceless)`
    /// where `braceless` is true for a single-declaration specification
    /// (`extern "C" int f();`, [dcl.link]/7) and false for a braced block
    /// (`extern "C" { ... }`).
    pub fn enclosing_linkage_spec(&self, d: DeclId) -> Option<(DeclId, LinkageLang, bool)> {
        let mut c = self.decls.lexical_ctx(d);
        for _ in 0..10_000 {
            let ctx = c?;
            match self.decls.get(ctx).kind() {
                DeclKind::LinkageSpec => {
                    let scope = self.decls.scope(ctx)?;
                    let lang = scope.linkage_lang()?;
                    let braceless = scope.aux & ScopeData::LINKAGE_BRACELESS != 0;
                    return Some((ctx, lang, braceless));
                }
                DeclKind::TranslationUnit => return None,
                _ => {}
            }
            c = self.decls.lexical_ctx(ctx);
        }
        None
    }

    /// True if `d` is lexically inside an `extern "C"` linkage
    /// specification, the innermost one deciding, through any enclosing
    /// namespaces, functions and classes (clang `isInExternCContext`).
    pub fn in_extern_c_context(&self, d: DeclId) -> bool {
        self.enclosing_linkage_spec(d).is_some_and(|(_, lang, _)| lang == LinkageLang::C)
    }

    /// True if `d`'s lexical context (through `LinkageSpec` and `Export`
    /// blocks) is a namespace or the translation unit.
    fn is_lexical_namespace_scope(&self, d: DeclId) -> bool {
        let mut c = self.decls.lexical_ctx(d);
        for _ in 0..MAX_CTX {
            let Some(ctx) = c else { return false };
            match self.decls.get(ctx).kind() {
                DeclKind::TranslationUnit | DeclKind::Namespace => return true,
                DeclKind::LinkageSpec | DeclKind::Export => c = self.decls.lexical_ctx(ctx),
                _ => return false,
            }
        }
        false
    }

    /// True when declaration `d` itself (independent of any earlier
    /// redeclaration in its namespace) establishes C language linkage
    /// ([dcl.link]/4-7): a non-template, non-member, non-friend
    /// namespace-scope function or variable with external linkage whose
    /// innermost lexically enclosing linkage specification is `extern "C"`
    /// and whose own declaration carries no internal-linkage storage or
    /// attribute.
    pub fn decl_has_own_c_language_linkage(&self, d: DeclId) -> bool {
        if self.lang_c {
            return false;
        }
        let n = self.decls.get(d);
        if n.has(DeclFlags::INVALID)
            || !matches!(n.kind(), DeclKind::Function | DeclKind::Var)
            || n.misc().friend() != FriendKind::None
            || self.described_template(d).is_some()
            || self.spec_info(d).is_some()
            || !self.is_file_context(d)
            || !self.is_lexical_namespace_scope(d)
            || !self.in_extern_c_context(d)
            || self.own_internal_by_storage(d)
        {
            return false;
        }
        self.formal_linkage(d) == Linkage::External
            && self.language_linkage(d) == LanguageLinkage::C
            && self.is_extern_c(d)
    }

    /// True when `d` and every redeclaration in its redeclaration chain
    /// individually carry C language linkage ([dcl.link]/4-7).
    pub fn all_redecls_c_language_linkage(&self, d: DeclId) -> bool {
        self.decl_has_own_c_language_linkage(d)
            && self.redecls_of(d).all(|r| self.decl_has_own_c_language_linkage(r))
    }

    /// True when any redeclaration of `d`'s entity in the translation unit is
    /// a function carrying a default argument (`[dcl.fct.default]/4`,
    /// `[over.match.best.general]/4`).
    pub fn c_language_linkage_entity_has_default_arg(&self, d: DeclId) -> bool {
        let entity = self.first(self.strip_shadow(d));
        self.redecls_of(entity).any(|r| {
            self.decls.get(r).kind() == DeclKind::Function
                && self.decls.function(r).is_some_and(|f| {
                    self.lists.iter::<DeclId>(f.params).any(|p| {
                        self.decls.param(p).is_some_and(|pd| {
                            pd.default_arg.is_some()
                                || pd.flags & ParamData::DEFAULT_ARG_PENDING != 0
                        })
                    })
                })
        })
    }

    /// Verbatim language-linkage record for declaration `d` ([dcl.link]/1-7).
    pub fn language_linkage_record(&self, d: DeclId) -> LanguageLinkageRecord {
        let linkage = self.language_linkage(d);
        let (linkage_spec, lexical_spec, braceless) = match self.enclosing_linkage_spec(d) {
            Some((ls, lang, braceless)) => (Some(ls), Some(lang), braceless),
            None => (None, None, false),
        };
        let all_redecls_c_linkage =
            linkage == LanguageLinkage::C && self.all_redecls_c_language_linkage(d);
        LanguageLinkageRecord {
            linkage,
            lexical_spec,
            linkage_spec,
            braceless,
            all_redecls_c_linkage,
        }
    }

    /// True if the namespace-scope function or variable `d` has internal
    /// linkage by its own declaration ([basic.link]/3), as the symbol's
    /// linkage counts it: `static`, `internal_linkage`, or a
    /// non-`extern`/non-`inline` non-volatile `const` variable (not in C,
    /// not attached to a named module, not directly in a braceless
    /// linkage specification, not a variable template specialization).
    pub fn internal_by_storage(&self, d: DeclId) -> bool {
        self.own_internal_by_storage(self.first(d))
    }

    /// Like [`Self::internal_by_storage`], inspecting declaration `decl`
    /// itself rather than canonicalizing to `self.first(decl)`.
    fn own_internal_by_storage(&self, decl: DeclId) -> bool {
        let n = self.decls.get(decl);
        if !self.is_file_context(decl) {
            return false;
        }
        // clang `internal_linkage` (a class's too: clang
        // `isInternalLinkageDecl` mangles it with `L`).
        if self.has_internal_linkage_attr(decl) {
            return true;
        }
        match n.kind() {
            DeclKind::Function => {
                self.decls.function(decl).is_some_and(|f| f.spec.storage() == FnStorage::Static)
            }
            DeclKind::Var | DeclKind::VarTemplateSpecialization => {
                let Some(v) = self.decls.var(decl) else { return false };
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
                    && (!self.modules.active || self.module_attachment(decl).is_none())
                    && v.spec.storage() != VarStorage::Extern
                    && !self.decls.is_single_line_linkage(decl)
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

    /// True if the semantic context of `d` is a namespace or the
    /// translation unit (or `d` has no parent context, i.e. `ast.tu`),
    /// looking through `LinkageSpec` (`extern "C"` / `extern "C++"`) and
    /// `Export` (`export { ... }`) blocks.
    ///
    /// Reads `d`'s semantic context (`ctx`), not its lexical context:
    /// global/namespace declarations, declarations inside namespace-scope
    /// `extern "C"` or `export` blocks, namespaces, `ast.tu`, and
    /// unqualified hidden friend functions (whose semantic context is the
    /// enclosing namespace) return `true`; class members (in-class and
    /// out-of-line definitions), function parameters/locals/block-scope
    /// `extern`s, enumerators (whose semantic context is the `Enum`), and
    /// `Friend` nodes return `false`. Bounded to [`MAX_CTX`] steps.
    pub fn is_file_context(&self, d: DeclId) -> bool {
        let mut c = self.decls.get(d).ctx();
        for _ in 0..MAX_CTX {
            let Some(ctx) = c else { return true };
            match self.decls.get(ctx).kind() {
                DeclKind::TranslationUnit | DeclKind::Namespace => return true,
                DeclKind::LinkageSpec | DeclKind::Export => c = self.decls.get(ctx).ctx(),
                _ => return false,
            }
        }
        false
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

    /// True if `ns` is an inline namespace ([namespace.def.general]/3:
    /// whether the namespace's original definition carries
    /// [`NamespaceData::INLINE`], which every reopening inherits).
    /// Returns `false` for non-namespaces (including `TranslationUnit`
    /// and `NamespaceAlias`).
    pub fn is_inline_namespace(&self, ns: DeclId) -> bool {
        self.decls.namespace(self.first(ns)).is_some_and(NamespaceData::is_inline)
    }

    /// Linkage of namespace (or global namespace `TranslationUnit`) `d`.
    fn namespace_linkage(&self, d: DeclId) -> Linkage {
        match self.decls.get(d).kind() {
            DeclKind::TranslationUnit => Linkage::External,
            DeclKind::Namespace => {
                if self.is_anonymous_namespace(d) || self.in_anonymous_namespace(d) {
                    Linkage::Internal
                } else {
                    Linkage::External
                }
            }
            _ => Linkage::None,
        }
    }

    /// Whether `d` (a first declaration, not a namespace) is an entity whose
    /// name can carry linkage under [basic.link]/3-5.
    fn is_linkage_entity(&self, d: DeclId) -> bool {
        match self.decls.get(d).kind() {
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
                self.closure_lambda(d).is_none()
                    && (!self.decls.get(d).name().is_empty()
                        || self.decls.typedef_for_anon(d).is_some())
            }
            DeclKind::CXXDeductionGuide => false,
            k => k.is_function(),
        }
    }

    /// Formal linkage of the name of declaration `d` by the language rule of
    /// [basic.link]/3-6 (clang `NamedDecl::getFormalLinkage`): does NOT weaken
    /// by declared type or template arguments. Used by `std::meta::has_*_linkage`,
    /// sema's redeclaration / module-exposure checks, and [`Ast::is_tu_local`].
    pub fn formal_linkage(&self, d: DeclId) -> Linkage {
        self.formal_linkage_depth(d, 0)
    }

    fn formal_linkage_depth(&self, d: DeclId, depth: usize) -> Linkage {
        let d = self.first(d);
        let k = self.decls.get(d).kind();
        if matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit) {
            return self.namespace_linkage(d);
        }
        if !self.is_linkage_entity(d) || depth > MAX_CTX {
            return Linkage::None;
        }
        let Some(c) = self.semantic_parent(d) else { return Linkage::None };
        let base = match self.decls.get(c).kind() {
            // [basic.link]/6: a block-scope function declaration or
            // `extern` variable whose first declaration it is declares a
            // member of the innermost enclosing namespace.
            k if k.is_function() => {
                if !self.is_block_scope_extern(d) {
                    Linkage::None
                } else if self.in_anonymous_namespace(d)
                    && !self.extern_c_escapes_unnamed_namespace(d)
                {
                    Linkage::Internal
                } else {
                    Linkage::External
                }
            }
            // [basic.link]/5: a member takes its class's linkage.
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => {
                let cls = self.formal_linkage_depth(c, depth + 1);
                if cls != Linkage::None && self.has_internal_linkage_attr(d) {
                    Linkage::Internal
                } else {
                    cls
                }
            }
            DeclKind::TranslationUnit | DeclKind::Namespace => self.namespace_scope_linkage(d),
            _ => Linkage::None,
        };
        if base == Linkage::None {
            return Linkage::None;
        }
        if let Some((_, s)) = self.spec_info(d) {
            let is_var = matches!(
                self.decls.get(d).kind(),
                DeclKind::Var | DeclKind::VarTemplateSpecialization
            );
            if is_var {
                if s.kind != SpecKind::ExplicitSpecialization
                    && var_spec_pattern_has_internal_attr(self, s.from)
                {
                    return Linkage::Internal;
                }
            } else {
                let tmpl = self.formal_linkage_depth(s.template, depth + 1);
                if tmpl != Linkage::None {
                    return weaker(base, tmpl);
                }
            }
        } else if let Some((_, p)) = self.partial_spec_info(d) {
            let tmpl = self.formal_linkage_depth(p.template, depth + 1);
            if tmpl != Linkage::None {
                return weaker(base, tmpl);
            }
        }
        base
    }

    /// The effective / symbol linkage of declaration `d` (clang
    /// `NamedDecl::getLinkageInternal`, spec/ast.md §4.5, §29.4, WP-3899):
    ///
    /// - Starts from [`Ast::formal_linkage`] (so local entities, closure
    ///   types, unnamed classes without typedef names for linkage purposes,
    ///   non-static data members, enumerators, parameters, aliases, and
    ///   deduction guides answer [`Linkage::None`]; namespaces answer
    ///   [`Linkage::Internal`] when unnamed or in an unnamed namespace and
    ///   [`Linkage::External`] otherwise; `TemplateParamObject` answers the
    ///   weaker of its type's and value's linkage).
    /// - For an explicit specialization, partial specialization, or
    ///   instantiation of a function, class, or variable template, weakens
    ///   by the template's linkage and the linkage of every entity named by
    ///   its template arguments (recursively through compound types, packs,
    ///   nested specializations, template template arguments, pointer /
    ///   reference / member-pointer / reflection / class-type NTTPs, and
    ///   closure types / local classes); template arguments never weaken to
    ///   [`Linkage::None`].
    /// - For a non-`extern "C"` namespace-scope or class-member function or
    ///   variable, weakens by its declared type (parameter types and
    ///   non-deduced return type for functions; variable type for variables),
    ///   agreeing with `kiln_abi::mangle::is_internal_symbol` and LLVM IR
    ///   linkage for every emitted symbol with linkage.
    pub fn linkage(&self, d: DeclId) -> Linkage {
        let d = self.first(d);
        match self.decls.get(d).kind() {
            DeclKind::Namespace | DeclKind::TranslationUnit => self.namespace_linkage(d),
            DeclKind::TemplateParamObject => LinkageWalk::new(self).entity_ref_linkage(d),
            _ => LinkageWalk::new(self).decl_linkage(d, 0),
        }
    }

    /// Linkage of a frozen constant object (`PtrBase::Const`, WP-4293): the
    /// weaker of its type's linkage and its embedded values' linkage (matching
    /// `DeclKind::TemplateParamObject`).
    pub fn const_object_linkage(&self, c: ConstValueId) -> Linkage {
        let mut w = LinkageWalk::new(self);
        weaker(w.type_arg_linkage(self.consts.ty(c)), w.value_linkage(c))
    }

    /// The weakest linkage of what template argument list `list` names
    /// ([`Linkage::Internal`] for a name another unit can have for
    /// something else).
    pub fn args_linkage(&self, list: ArgListId) -> Linkage {
        LinkageWalk::new(self).args_linkage(list)
    }

    /// Whether declaration `d` designates a TU-local entity by
    /// [basic.link]/15-16 (spec/ast.md §4.5 / §29.4, WP-3899), built bullet
    /// by bullet independently of [`Ast::linkage`]:
    ///
    /// - `Some(true)` when `d` is proven TU-local by [basic.link]/15.1-15.4
    ///   (and /16 for template argument values and reflections):
    ///   - an unnamed namespace or namespace inside one;
    ///   - a type, function, variable, or template with internal formal
    ///     linkage (/15.1.1);
    ///   - a type, function, variable, template, type alias, typedef, or
    ///     parameter without linkage declared (or introduced by a lambda)
    ///     within the definition of a TU-local entity (/15.1.2), or a
    ///     namespace alias in a TU-local scope or aliasing a TU-local
    ///     namespace;
    ///   - a type with no name (unnamed class/enum without a typedef name
    ///     for linkage purposes, or closure type) defined outside a
    ///     class-specifier, function body, or initializer (/15.2);
    ///   - a specialization or partial specialization of a TU-local template
    ///     (/15.3) or with a TU-local template argument (/15.4, /16), or a
    ///     member of a TU-local class template specialization;
    ///   - a `TemplateParamObject` whose type or value is TU-local (/16).
    /// - `Some(false)` when none of /15.1-15.4 applies (note: /15.5 — a
    ///   specialization whose declaration/body is a module exposure —
    ///   requires sema's exposure analysis and is not checked on the AST).
    /// - `None` when undecidable (e.g. a cyclic dependency, an unpopulated
    ///   `DataMemberSpec` description, an unevaluated/dependent template
    ///   argument expression or type, or an unknown lifetime-extended
    ///   temporary).
    pub fn is_tu_local(&self, d: DeclId) -> Option<bool> {
        TuLocalWalk::new(self).decl(d)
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
                if vk != DeclKind::Var
                    || templated
                    || matches!(var.templ.get(), Some((TemplLinkKind::Specialization, _)))
                {
                    return false;
                }
                let ty = self.decls.get(p).ty().unwrap_or(QualType::ERROR);
                let ty = self.types.canonical(ty);
                let exported = var.spec.is_inline()
                    || var.spec.storage() == VarStorage::Extern
                    || (self.modules.active && self.module_attachment(p).is_some())
                    || self.is_extern_c(p);
                self.const_non_volatile(ty) && !exported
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

/// Memoized, cycle-safe recursive effective-linkage walk over declarations,
/// types, template argument lists, and constant values (WP-3899).
///
/// Memoization prevents exponential blowup on shared DAGs of nested template
/// specializations (e.g. `A9 = F<A8, A8, ...>`). Any node whose computation
/// observes an `InProgress` entry removes its temporary mark rather than
/// caching a cycle-tainted value.
struct LinkageWalk<'a> {
    ast: &'a Ast,
    decl_memo: FxHashMap<DeclId, Memo<Linkage>>,
    type_memo: FxHashMap<QualType, Memo<Linkage>>,
    tag_memo: FxHashMap<DeclId, Memo<Linkage>>,
    ent_memo: FxHashMap<DeclId, Memo<Linkage>>,
    value_memo: FxHashMap<ConstValueId, Memo<Linkage>>,
    refl_memo: FxHashMap<ReflectionId, Memo<Linkage>>,
    saw_cycle: bool,
    #[cfg(test)]
    value_visits: usize,
}

impl<'a> LinkageWalk<'a> {
    fn new(ast: &'a Ast) -> Self {
        Self {
            ast,
            decl_memo: FxHashMap::default(),
            type_memo: FxHashMap::default(),
            tag_memo: FxHashMap::default(),
            ent_memo: FxHashMap::default(),
            value_memo: FxHashMap::default(),
            refl_memo: FxHashMap::default(),
            saw_cycle: false,
            #[cfg(test)]
            value_visits: 0,
        }
    }

    /// Effective linkage for declaration `d` (not a namespace or
    /// `TemplateParamObject`): formal linkage weakened by template/args and
    /// (for non-`extern "C"` namespace-scope/class-member functions and
    /// variables) by declared type.
    fn decl_linkage(&mut self, d: DeclId, depth: usize) -> Linkage {
        let ast = self.ast;
        let d = ast.first(d);
        if !ast.is_linkage_entity(d) || depth > MAX_CTX {
            return Linkage::None;
        }
        match self.decl_memo.get(&d).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return Linkage::External;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.decl_memo.insert(d, Memo::InProgress);
        let r = self.compute_decl_linkage(d, depth);
        if self.saw_cycle {
            self.decl_memo.remove(&d);
        } else {
            self.decl_memo.insert(d, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    fn compute_decl_linkage(&mut self, d: DeclId, depth: usize) -> Linkage {
        let ast = self.ast;
        let Some(c) = ast.semantic_parent(d) else { return Linkage::None };
        let base = match ast.decls.get(c).kind() {
            k if k.is_function() => {
                if !ast.is_block_scope_extern(d) {
                    Linkage::None
                } else if ast.in_anonymous_namespace(d)
                    && !ast.extern_c_escapes_unnamed_namespace(d)
                {
                    Linkage::Internal
                } else if ast.modules.active
                    && ast.module_attachment(d).is_some()
                    && !ast
                        .redecls_of(d)
                        .any(|r| !ast.is_block_scope_extern(r) && ast.is_exported(r))
                {
                    Linkage::Module
                } else {
                    Linkage::External
                }
            }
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
        let mut l = base;
        if let Some((_, s)) = ast.spec_info(d) {
            let is_var = matches!(
                ast.decls.get(d).kind(),
                DeclKind::Var | DeclKind::VarTemplateSpecialization
            );
            if is_var {
                // Explicit specializations of a `static` / `internal_linkage`
                // variable template keep their own declared linkage (clang
                // `getLVForNamespaceScopeDecl`); instantiations copy `static`
                // from their matched pattern (`s.from`), so only an
                // `internal_linkage` attribute on `s.from` weakens `l` here.
                if s.kind != SpecKind::ExplicitSpecialization
                    && var_spec_pattern_has_internal_attr(ast, s.from)
                {
                    l = Linkage::Internal;
                }
            } else {
                let tmpl = self.decl_linkage(s.template, depth + 1);
                l = weaker(l, if tmpl == Linkage::None { Linkage::Internal } else { tmpl });
            }
            if l != Linkage::Internal {
                l = weaker(l, self.args_linkage(s.args));
            }
        } else if let Some((_, p)) = ast.partial_spec_info(d) {
            let tmpl = self.decl_linkage(p.template, depth + 1);
            l = weaker(l, if tmpl == Linkage::None { Linkage::Internal } else { tmpl });
            if l != Linkage::Internal {
                l = weaker(l, self.args_linkage(p.args));
            }
        }
        if l == Linkage::Internal {
            return Linkage::Internal;
        }
        // Weakening by declared type for non-`extern "C"` namespace-scope and
        // class-member functions and variables (clang `getLVForNamespaceScopeDecl`,
        // `getLVForClassMember`, `kiln_abi::mangle::is_unique_external`).
        if !ast.is_extern_c(d) {
            let member = is_record_kind(ast.decls.get(c).kind());
            if member || ast.is_file_context(d) || ast.is_block_scope_extern(d) {
                let node = ast.decls.get(d);
                let kind = node.kind();
                if matches!(kind, DeclKind::Var | DeclKind::VarTemplateSpecialization)
                    && let Some(ty) = node.ty()
                {
                    l = weaker(l, self.type_arg_linkage(ty));
                } else if is_function_kind(kind)
                    && let Some(ty) = node.ty()
                {
                    l = weaker(l, self.fn_type_linkage(d, ty));
                }
            }
        }
        l
    }

    /// Weakest linkage named by template argument list `list`
    /// (`Internal`, `Module`, or `External` — never `None`).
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
            // A template argument can never weaken a specialization to `None`.
            let al = if al == Linkage::None { Linkage::Internal } else { al };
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
        match self.type_memo.get(&t).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return Linkage::External;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.type_memo.insert(t, Memo::InProgress);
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
        if self.saw_cycle {
            self.type_memo.remove(&t);
        } else {
            self.type_memo.insert(t, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    /// Linkage of class or enumeration `d` as a template argument or declared
    /// type (`Internal`, `Module`, or `External`).
    fn tag_arg_linkage(&mut self, d: DeclId) -> Linkage {
        let ast = self.ast;
        let d = ast.first(d);
        match self.tag_memo.get(&d).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return Linkage::External;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.tag_memo.insert(d, Memo::InProgress);
        let r = self.compute_tag_arg_linkage(d);
        if self.saw_cycle {
            self.tag_memo.remove(&d);
        } else {
            self.tag_memo.insert(d, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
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
                if ck == DeclKind::ParmVar {
                    // A numbered default-argument closure takes the
                    // function's linkage, including out-of-line methods
                    // (kiln_abi::mangle::Vis::compute_tag).
                    return ast
                        .decls
                        .get(c)
                        .ctx()
                        .map_or(Linkage::Internal, |f| self.entity_ref_linkage(f));
                }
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
            // arg or `decltype`/`noexcept` lambda in a variable template
            // initializer at file/namespace/class/function scope). An
            // anonymous-namespace closure is intentionally kept `Internal`
            // (spec/sema-lambda.md §3.5); inside a function, clang's
            // `getLVForClosure` uses the function's own linkage directly
            // (`entity_ref_linkage`, so a numbered closure in a non-inline
            // external function — e.g. from a variable template's `decltype`
            // declared type — is `linkonce_odr` while a `static` function's
            // stays `Internal`).
            if ast.in_anonymous_namespace(d) {
                return Linkage::Internal;
            }
            return match ast.semantic_parent(d) {
                Some(f) if is_function_kind(ast.decls.get(f).kind()) => self.entity_ref_linkage(f),
                Some(r) if is_record_kind(ast.decls.get(r).kind()) => self.tag_arg_linkage(r),
                Some(ns) if ast.decls.get(ns).kind() == DeclKind::Namespace => Linkage::External,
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
        if ast.has_internal_linkage_attr(v) {
            return Linkage::Internal;
        }
        let mut l = match ast.semantic_parent(v) {
            Some(f) if is_function_kind(ast.decls.get(f).kind()) => {
                if ast.is_static_local(v) {
                    self.local_owner_linkage(f)
                } else if ast.is_block_scope_extern(v) {
                    if ast.modules.active
                        && ast.module_attachment(v).is_some()
                        && !ast
                            .redecls_of(v)
                            .any(|r| !ast.is_block_scope_extern(r) && ast.is_exported(r))
                    {
                        Linkage::Module
                    } else {
                        Linkage::External
                    }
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
                if ast.internal_by_declaration(v) {
                    return Linkage::Internal;
                }
                if ast.modules.active && ast.module_attachment(v).is_some() && !ast.is_exported(v) {
                    Linkage::Module
                } else {
                    Linkage::External
                }
            }
            _ => Linkage::Internal,
        };
        if let Some((_, s)) = ast.spec_info(v) {
            if s.kind != SpecKind::ExplicitSpecialization
                && var_spec_pattern_has_internal_attr(ast, s.from)
            {
                l = Linkage::Internal;
            }
            if l != Linkage::Internal {
                l = weaker(l, self.args_linkage(s.args));
            }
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
    /// template argument, reflection) (`Internal`, `Module`, or `External`).
    fn entity_ref_linkage(&mut self, d: DeclId) -> Linkage {
        let ast = self.ast;
        let d = ast.first(d);
        match self.ent_memo.get(&d).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return Linkage::External;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.ent_memo.insert(d, Memo::InProgress);
        let r = self.compute_entity_ref_linkage(d);
        if self.saw_cycle {
            self.ent_memo.remove(&d);
        } else {
            self.ent_memo.insert(d, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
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
            DeclKind::TranslationUnit | DeclKind::Namespace => return ast.namespace_linkage(decl),
            DeclKind::NamespaceAlias => return self.namespace_alias_linkage(decl),
            DeclKind::Field | DeclKind::IndirectField | DeclKind::EnumConstant => {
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

        let link = self.decl_linkage(decl, 0);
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
        link
    }

    /// Linkage of a namespace alias when reflected: must be at non-anonymous
    /// namespace scope AND alias a non-anonymous namespace.
    fn namespace_alias_linkage(&self, decl: DeclId) -> Linkage {
        let ast = self.ast;
        if ast.in_anonymous_namespace(decl) || ast.in_function(decl) {
            return Linkage::Internal;
        }
        let target = ast.resolve_alias(decl);
        if target == decl {
            return Linkage::Internal;
        }
        match ast.namespace_linkage(target) {
            Linkage::None => Linkage::Internal,
            l => l,
        }
    }

    /// Linkage of a kept type alias declaration (`TypeView::Typedef`) before
    /// canonicalization, when reflected (`^^AA`).
    fn type_alias_decl_linkage(&mut self, decl: DeclId) -> Linkage {
        let ast = self.ast;
        let decl = ast.first(decl);
        if ast.in_anonymous_namespace(decl) || ast.in_function(decl) {
            return Linkage::Internal;
        }
        if let Some(parent) = ast.semantic_parent(decl)
            && is_record_kind(ast.decls.get(parent).kind())
        {
            return self.tag_arg_linkage(parent);
        }
        Linkage::External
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

    /// Weakest linkage named by reflection `id`.
    fn reflection_linkage(&mut self, id: ReflectionId) -> Linkage {
        if id == ReflectionId::NULL {
            return Linkage::External;
        }
        match self.refl_memo.get(&id).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return Linkage::External;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.refl_memo.insert(id, Memo::InProgress);
        let r = self.compute_reflection_linkage(id);
        if self.saw_cycle {
            self.refl_memo.remove(&id);
        } else {
            self.refl_memo.insert(id, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    fn compute_reflection_linkage(&mut self, id: ReflectionId) -> Linkage {
        let ast = self.ast;
        match ast.reflections.get(id) {
            Reflectee::Null => Linkage::External,
            Reflectee::Type(q) => {
                // Inspect kept type/template alias BEFORE canonicalizing `q`.
                let alias_link = match ast.types.view(q.ty()) {
                    TypeView::Typedef { decl, .. } => self.type_alias_decl_linkage(decl),
                    TypeView::TemplateSpecialization { name, args, alias: true, .. } => {
                        weaker(self.template_name_linkage(name), self.args_linkage(args))
                    }
                    _ => Linkage::External,
                };
                if alias_link == Linkage::Internal {
                    return Linkage::Internal;
                }
                weaker(alias_link, self.type_arg_linkage(q))
            }
            Reflectee::Decl(d) => self.entity_ref_linkage(d),
            Reflectee::Namespace(d) => match ast.namespace_linkage(d) {
                Linkage::None => Linkage::Internal,
                l => l,
            },
            Reflectee::NamespaceAlias(d) => self.namespace_alias_linkage(d),
            Reflectee::Template(n) => self.template_name_linkage(n),
            Reflectee::Value(v) | Reflectee::Object(v) => self.value_linkage(v),
            Reflectee::BaseSpec(d, i) => {
                let mut l = self.tag_arg_linkage(d);
                if l != Linkage::Internal
                    && let Some(def) = ast.definition(d)
                    && let Some(base) = ast.decls.bases(def, &ast.lists).nth(i as usize)
                {
                    l = weaker(l, self.type_arg_linkage(base.ty));
                }
                l
            }
            Reflectee::FnParam(f, _) => self.entity_ref_linkage(f),
            Reflectee::DataMemberSpec(s) => match ast.reflections.dms(s) {
                Some(d) => {
                    let mut l = self.type_arg_linkage(d.ty);
                    for &a in &d.annotations {
                        if l == Linkage::Internal {
                            break;
                        }
                        l = weaker(l, self.reflection_linkage(a));
                    }
                    l
                }
                // Matches `kiln_abi::mangle::reflect::reflection_externally_visible_in`
                // (emits TU-local `ds_<id>_` when no DMS description is attached).
                None => Linkage::Internal,
            },
            Reflectee::Annotation(_) => Linkage::Internal,
        }
    }

    /// Weakest linkage named by constant value `value` (recursively through
    /// pointers, references, member pointers, reflections, and aggregate
    /// relocations).
    fn value_linkage(&mut self, value: ConstValueId) -> Linkage {
        let ast = self.ast;
        match ast.consts.get(value) {
            ConstValue::Scalar(Scalar::Pointer {
                base:
                    PtrBase::StringLit { .. }
                    | PtrBase::Label { .. }
                    | PtrBase::LabelDiff { .. }
                    | PtrBase::Absolute,
                ..
            }) => return Linkage::Internal,
            ConstValue::Scalar(
                Scalar::Int { .. }
                | Scalar::Bool { .. }
                | Scalar::Float { .. }
                | Scalar::Null { .. },
            ) => return Linkage::External,
            _ => {}
        }
        match self.value_memo.get(&value).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return Linkage::External;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.value_memo.insert(value, Memo::InProgress);
        let r = self.compute_value_linkage(value);
        if self.saw_cycle {
            self.value_memo.remove(&value);
        } else {
            self.value_memo.insert(value, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    fn compute_value_linkage(&mut self, value: ConstValueId) -> Linkage {
        #[cfg(test)]
        {
            self.value_visits += 1;
        }
        let ast = self.ast;
        match ast.consts.get(value) {
            ConstValue::Scalar(Scalar::Pointer { base, .. }) => match base {
                PtrBase::Decl(d) | PtrBase::Function(d) => self.entity_ref_linkage(d),
                PtrBase::Temporary(t) => ast
                    .decls
                    .lifetime_extended(t)
                    .map_or(Linkage::External, |l| self.entity_ref_linkage(l.extending)),
                PtrBase::TypeInfo(t) => self.type_arg_linkage(t),
                PtrBase::Const(c) => {
                    weaker(self.type_arg_linkage(ast.consts.ty(c)), self.value_linkage(c))
                }
                PtrBase::StringLit { .. }
                | PtrBase::Label { .. }
                | PtrBase::LabelDiff { .. }
                | PtrBase::Absolute => Linkage::Internal,
            },
            ConstValue::Scalar(Scalar::MemberPtr { member, .. }) => self.entity_ref_linkage(member),
            ConstValue::Scalar(Scalar::Reflection { id, .. }) => self.reflection_linkage(id),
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

/// Memoized, cycle-safe [basic.link]/15-16 TU-locality walk, independent of
/// [`Ast::linkage`].
struct TuLocalWalk<'a> {
    ast: &'a Ast,
    decl_memo: FxHashMap<DeclId, Memo<Option<bool>>>,
    type_memo: FxHashMap<(QualType, bool), Memo<Option<bool>>>,
    value_memo: FxHashMap<ConstValueId, Memo<Option<bool>>>,
    refl_memo: FxHashMap<ReflectionId, Memo<Option<bool>>>,
    saw_cycle: bool,
    #[cfg(test)]
    value_visits: usize,
}

impl<'a> TuLocalWalk<'a> {
    fn new(ast: &'a Ast) -> Self {
        Self {
            ast,
            decl_memo: FxHashMap::default(),
            type_memo: FxHashMap::default(),
            value_memo: FxHashMap::default(),
            refl_memo: FxHashMap::default(),
            saw_cycle: false,
            #[cfg(test)]
            value_visits: 0,
        }
    }

    fn decl(&mut self, d: DeclId) -> Option<bool> {
        let d = self.ast.first(d);
        match self.decl_memo.get(&d).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return None;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.decl_memo.insert(d, Memo::InProgress);
        let r = self.compute_decl(d);
        if self.saw_cycle {
            self.decl_memo.remove(&d);
        } else {
            self.decl_memo.insert(d, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    fn compute_decl(&mut self, d: DeclId) -> Option<bool> {
        let ast = self.ast;
        let node = ast.decls.get(d);
        let k = node.kind();
        match k {
            DeclKind::TranslationUnit => Some(false),
            // [basic.link]/4, /15: unnamed namespaces and namespaces within them.
            DeclKind::Namespace => {
                Some(ast.is_anonymous_namespace(d) || ast.in_anonymous_namespace(d))
            }
            // [basic.link]/15.1: a type alias / typedef has no linkage and is
            // TU-local when declared within a TU-local entity (e.g. an unnamed
            // namespace, TU-local class, or TU-local function).
            DeclKind::TypeAlias | DeclKind::Typedef => {
                ast.semantic_parent(d).map_or(Some(false), |p| self.decl(p))
            }
            // A namespace alias is TU-local when declared within a TU-local
            // entity or aliasing a TU-local namespace.
            DeclKind::NamespaceAlias => {
                let scope = ast.semantic_parent(d).map_or(Some(false), |p| self.decl(p));
                if scope == Some(true) {
                    return Some(true);
                }
                let target = ast.resolve_alias(d);
                let target_tu = if target == d { None } else { self.decl(target) };
                opt_or(scope, target_tu)
            }
            // [basic.link]/16: a template parameter object is TU-local if its
            // type or value is TU-local.
            DeclKind::TemplateParamObject => {
                let ty = node.ty().map_or(Some(false), |t| self.ty(t, false));
                if ty == Some(true) {
                    return Some(true);
                }
                let val =
                    ast.templates.param_object_value(d).map_or(Some(false), |v| self.value(v));
                opt_or(ty, val)
            }
            // [basic.link]/15.1.2: a function parameter is a variable without
            // linkage, TU-local iff its enclosing function (or befriending
            // class, for a friend prototype parameter) is TU-local.
            DeclKind::ParmVar => ast.semantic_parent(d).map_or(Some(false), |p| {
                let p = if ast.decls.get(p).kind() == DeclKind::Friend {
                    ast.semantic_parent(p).unwrap_or(p)
                } else {
                    p
                };
                self.decl(p)
            }),
            // Classes and enumerations: [basic.link]/15.1-15.4.
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Enum => self.record_or_enum(d),
            // Variables, functions, and templates: [basic.link]/15.1, /15.3, /15.4.
            DeclKind::Var
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept => self.var_fn_or_template(d),
            k if is_function_kind(k) => self.var_fn_or_template(d),
            // Non-entities or declarations not covered by [basic.link]/15
            // (data members, enumerators, using-declarations, template
            // parameters, deduction guides, etc.).
            _ => Some(false),
        }
    }

    fn record_or_enum(&mut self, d: DeclId) -> Option<bool> {
        let ast = self.ast;
        // Closure types: [basic.link]/15.1.2 and /15.2.
        if let Some(l) = ast.closure_lambda(d) {
            return self.closure(d, l);
        }
        // /15.1.1: has a name with internal linkage.
        let fl = ast.formal_linkage(d);
        if fl == Linkage::Internal {
            return Some(true);
        }
        // /15.1.2 & /15.2: does not have a name with linkage.
        if fl == Linkage::None {
            let unnamed =
                ast.decls.get(d).name().is_empty() && ast.decls.typedef_for_anon(d).is_none();
            let parent = ast.semantic_parent(d)?;
            let pk = ast.decls.get(parent).kind();
            if unnamed && matches!(pk, DeclKind::TranslationUnit | DeclKind::Namespace) {
                // /15.2: a type with no name defined outside a class-specifier,
                // function body, or initializer.
                return Some(true);
            }
            // /15.1.2: declared within the definition of a TU-local entity
            // (or inside a class-specifier / function body of one).
            return self.decl(parent);
        }
        // /15.3 & /15.4: specialization or partial specialization of a TU-local
        // template or with any TU-local template argument.
        let mut res = Some(false);
        if let Some(parent) = ast.semantic_parent(d)
            && is_record_kind(ast.decls.get(parent).kind())
        {
            res = opt_or(res, self.decl(parent));
            if res == Some(true) {
                return Some(true);
            }
        }
        if let Some((_, s)) = ast.spec_info(d) {
            res = opt_or(res, self.decl(s.template));
            if res == Some(true) {
                return Some(true);
            }
            res = opt_or(res, self.args(s.args, false));
        } else if let Some((_, p)) = ast.partial_spec_info(d) {
            res = opt_or(res, self.decl(p.template));
            if res == Some(true) {
                return Some(true);
            }
            res = opt_or(res, self.args(p.args, true));
        }
        res
    }

    /// [basic.link]/15.1.2 and /15.2 for closure type `d` of lambda `l`.
    fn closure(&mut self, d: DeclId, l: LambdaId) -> Option<bool> {
        let ast = self.ast;
        let parent = ast.semantic_parent(d);
        if let Some(p) = parent {
            let pk = ast.decls.get(p).kind();
            // Inside a function body: TU-local iff the enclosing function is (/15.1.2).
            if is_function_kind(pk) {
                return self.decl(p);
            }
            // Inside a class-specifier: TU-local iff the enclosing class (or
            // owning static data member) is (/15.1.2).
            if is_record_kind(pk) {
                if let Some(owner) = ast.closure_owner(d)
                    && matches!(
                        ast.decls.get(owner).kind(),
                        DeclKind::Var
                            | DeclKind::VarTemplateSpecialization
                            | DeclKind::VarTemplatePartialSpecialization
                    )
                {
                    return self.decl(owner);
                }
                return self.decl(p);
            }
            // Inside an unnamed namespace at namespace scope: TU-local (/15.1.2).
            if pk == DeclKind::Namespace && self.decl(p) == Some(true) {
                return Some(true);
            }
        }
        let owner = ast.closure_owner(d)?;
        let m = ast.exprs.lambdas.get(l).mangling;
        match ast.decls.get(owner).kind() {
            DeclKind::Var
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization => {
                let owner_tu = self.decl(owner);
                if owner_tu == Some(true) {
                    return Some(true);
                }
                // /15.2 excludes a lambda in an initializer of a non-TU-local
                // variable (`auto el = []{};`); a lambda in the variable's
                // type (`decltype([]{}) x;`) is outside any initializer.
                let in_init = m.context == Some(owner)
                    || ast
                        .decls
                        .var(owner)
                        .is_some_and(|v| v.init.is_some() && owner.raw() < d.raw());
                if in_init { owner_tu } else { Some(true) }
            }
            DeclKind::Field => ast.semantic_parent(owner).and_then(|cls| self.decl(cls)),
            DeclKind::ParmVar => {
                let fn_tu = ast.semantic_parent(owner).and_then(|f| {
                    let f = if ast.decls.get(f).kind() == DeclKind::Friend {
                        ast.semantic_parent(f).unwrap_or(f)
                    } else {
                        f
                    };
                    self.decl(f)
                });
                if fn_tu == Some(true) {
                    return Some(true);
                }
                // A default argument is an initializer; a parameter type is not.
                let in_default = m.context == Some(owner)
                    || ast
                        .decls
                        .param(owner)
                        .is_some_and(|p| p.default_arg.is_some() && owner.raw() < d.raw());
                if in_default { fn_tu } else { Some(true) }
            }
            // Defined outside any class-specifier, function body, or initializer
            // (e.g. `static_assert`, type alias, default template argument,
            // concept, function signature / requires-clause at namespace scope).
            DeclKind::TranslationUnit
            | DeclKind::Namespace
            | DeclKind::TypeAlias
            | DeclKind::Typedef
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::Concept => Some(true),
            k if is_function_kind(k) || is_record_kind(k) => Some(true),
            _ => None,
        }
    }

    fn var_fn_or_template(&mut self, d: DeclId) -> Option<bool> {
        let ast = self.ast;
        // /15.1.1: has a name with internal linkage.
        let fl = ast.formal_linkage(d);
        if fl == Linkage::Internal {
            return Some(true);
        }
        // /15.1.2: does not have a name with linkage and is declared within the
        // definition of a TU-local entity.
        if fl == Linkage::None {
            return ast.semantic_parent(d).map_or(Some(false), |p| self.decl(p));
        }
        // Member of a TU-local class template specialization (e.g. `C<X>::m`).
        let mut res = Some(false);
        if let Some(parent) = ast.semantic_parent(d)
            && is_record_kind(ast.decls.get(parent).kind())
        {
            res = opt_or(res, self.decl(parent));
            if res == Some(true) {
                return Some(true);
            }
        }
        // /15.3 & /15.4: specialization / partial specialization of a TU-local
        // template or with any TU-local template argument.
        if let Some((_, s)) = ast.spec_info(d) {
            res = opt_or(res, self.decl(s.template));
            if res == Some(true) {
                return Some(true);
            }
            res = opt_or(res, self.args(s.args, false));
        } else if let Some((_, p)) = ast.partial_spec_info(d) {
            res = opt_or(res, self.decl(p.template));
            if res == Some(true) {
                return Some(true);
            }
            res = opt_or(res, self.args(p.args, true));
        }
        res
    }

    fn args(&mut self, list: ArgListId, allow_template_parms: bool) -> Option<bool> {
        let ast = self.ast;
        let mut res = Some(false);
        for a in ast.types.args(list) {
            let cur = match a.view() {
                ArgView::Type(q) => self.ty(q, allow_template_parms),
                ArgView::Value { ty, value } => {
                    opt_or(self.ty(ty, allow_template_parms), self.value(value))
                }
                ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                    self.template_name(n, allow_template_parms)
                }
                ArgView::Pack(p) => self.args(p, allow_template_parms),
                ArgView::Null => Some(false),
                ArgView::Expr { .. } | ArgView::Profile(_) => {
                    if allow_template_parms {
                        Some(false)
                    } else {
                        None
                    }
                }
            };
            res = opt_or(res, cur);
            if res == Some(true) {
                return Some(true);
            }
        }
        res
    }

    fn template_name(&mut self, n: TemplateNameId, allow_template_parms: bool) -> Option<bool> {
        let ast = self.ast;
        match ast.types.template_name_view(ast.types.canonical_template_name(n)) {
            TemplateName::Template(t) => self.decl(t),
            _ => {
                if allow_template_parms {
                    Some(false)
                } else {
                    None
                }
            }
        }
    }

    fn ty(&mut self, q: QualType, allow_template_parms: bool) -> Option<bool> {
        let ast = self.ast;
        if q == QualType::ERROR {
            return None;
        }
        let t = ast.types.canonical(q);
        if t == QualType::ERROR {
            return None;
        }
        let view = ast.types.canonical_view(t);
        match view {
            TypeView::Pointer(p)
            | TypeView::LValueRef(p)
            | TypeView::RValueRef(p)
            | TypeView::Complex(p)
            | TypeView::Atomic(p) => return self.ty(p, allow_template_parms),
            TypeView::ConstantArray(_)
            | TypeView::IncompleteArray(_)
            | TypeView::VariableArray { .. }
            | TypeView::Vector { .. } => {
                return ast
                    .types
                    .element(t)
                    .map_or(Some(false), |e| self.ty(e, allow_template_parms));
            }
            TypeView::PackExpansion { pattern, .. } => {
                return self.ty(pattern, allow_template_parms);
            }
            TypeView::MemberPointer { .. }
            | TypeView::Function(_)
            | TypeView::Record(_)
            | TypeView::Enum(_) => {}
            TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::Invalid
            | TypeView::UnresolvedUsing(_)
            | TypeView::DependentName { .. }
            | TypeView::DependentTemplateSpecialization { .. }
            | TypeView::DependentDecltype(_)
            | TypeView::TypeOf { underlying: None, .. }
            | TypeView::Auto { deduced: None, .. }
            | TypeView::DeducedTemplateSpecialization { deduced: None, .. }
            | TypeView::Splice { designated: None, .. }
            | TypeView::PackIndexing { selected: None, .. }
            | TypeView::UnaryTransform { result: None, .. }
            | TypeView::DependentSizedArray { .. }
            | TypeView::DependentBitInt { .. }
            | TypeView::DependentVector { .. }
            | TypeView::DependentAddrSpace { .. } => {
                return if allow_template_parms { Some(false) } else { None };
            }
            _ => return Some(false),
        }
        let key = (t, allow_template_parms);
        match self.type_memo.get(&key).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return None;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.type_memo.insert(key, Memo::InProgress);
        let r = match view {
            TypeView::MemberPointer { pointee, class } => opt_or(
                self.ty(QualType::unqual(class), allow_template_parms),
                self.ty(pointee, allow_template_parms),
            ),
            TypeView::Function(p) => {
                let mut res = self.ty(p.ret(), allow_template_parms);
                if res != Some(true) {
                    for &x in ast.types.params(&p) {
                        res = opt_or(res, self.ty(x, allow_template_parms));
                        if res == Some(true) {
                            break;
                        }
                    }
                }
                res
            }
            TypeView::Record(d) | TypeView::Enum(d) => self.decl(d),
            _ => Some(false),
        };
        if self.saw_cycle {
            self.type_memo.remove(&key);
        } else {
            self.type_memo.insert(key, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    /// [basic.link]/16.3: TU-locality of a reflection value.
    fn reflection(&mut self, id: ReflectionId) -> Option<bool> {
        if id == ReflectionId::NULL {
            return Some(false);
        }
        match self.refl_memo.get(&id).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return None;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.refl_memo.insert(id, Memo::InProgress);
        let r = self.compute_reflection(id);
        if self.saw_cycle {
            self.refl_memo.remove(&id);
        } else {
            self.refl_memo.insert(id, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    fn compute_reflection(&mut self, id: ReflectionId) -> Option<bool> {
        let ast = self.ast;
        match ast.reflections.get(id) {
            Reflectee::Null => Some(false),
            Reflectee::Type(q) => {
                // Inspect kept alias BEFORE canonicalizing `q`.
                let alias_tu = match ast.types.view(q.ty()) {
                    TypeView::Typedef { decl, .. } => self.decl(decl),
                    TypeView::TemplateSpecialization { name, args, alias: true, .. } => {
                        opt_or(self.template_name(name, false), self.args(args, false))
                    }
                    _ => Some(false),
                };
                if alias_tu == Some(true) {
                    return Some(true);
                }
                opt_or(alias_tu, self.ty(q, false))
            }
            Reflectee::Decl(d) => match ast.decls.get(d).kind() {
                // [basic.link]/16.3.1: reflection of a data member or
                // enumerator of a TU-local class/enum.
                DeclKind::Field | DeclKind::IndirectField | DeclKind::EnumConstant => {
                    ast.semantic_parent(d).and_then(|p| self.decl(p))
                }
                _ => self.decl(d),
            },
            Reflectee::Namespace(d) | Reflectee::NamespaceAlias(d) | Reflectee::FnParam(d, _) => {
                self.decl(d)
            }
            // [basic.link]/16.3.2: a reflected direct base-class relationship
            // (D, B) is TU-local if either D or B is TU-local.
            Reflectee::BaseSpec(d, i) => {
                let derived = self.decl(d);
                if derived == Some(true) {
                    return Some(true);
                }
                let base = ast
                    .definition(d)
                    .and_then(|def| ast.decls.bases(def, &ast.lists).nth(i as usize))
                    .and_then(|b| self.ty(b.ty, false));
                opt_or(derived, base)
            }
            Reflectee::Template(n) => self.template_name(n, false),
            Reflectee::Value(v) | Reflectee::Object(v) => self.value(v),
            // [basic.link]/16.3.3: DataMemberSpec is TU-local when its type
            // (or an annotation) is TU-local; unknown (`None`) if the DMS table
            // has not been populated on `Ast`.
            Reflectee::DataMemberSpec(s) => match ast.reflections.dms(s) {
                Some(d) => {
                    let mut res = self.ty(d.ty, false);
                    if res != Some(true) {
                        for &a in &d.annotations {
                            res = opt_or(res, self.reflection(a));
                            if res == Some(true) {
                                break;
                            }
                        }
                    }
                    res
                }
                None => None,
            },
            Reflectee::Annotation(_) => Some(true),
        }
    }

    /// [basic.link]/16: TU-locality of a constant value (template argument or
    /// `TemplateParamObject` value).
    fn value(&mut self, value: ConstValueId) -> Option<bool> {
        let ast = self.ast;
        match ast.consts.get(value) {
            ConstValue::Scalar(Scalar::Pointer {
                base:
                    PtrBase::StringLit { .. }
                    | PtrBase::Label { .. }
                    | PtrBase::LabelDiff { .. }
                    | PtrBase::Absolute,
                ..
            }) => return Some(true),
            ConstValue::Scalar(
                Scalar::Int { .. }
                | Scalar::Bool { .. }
                | Scalar::Float { .. }
                | Scalar::Null { .. },
            ) => return Some(false),
            _ => {}
        }
        match self.value_memo.get(&value).copied() {
            Some(Memo::Done(r)) => return r,
            Some(Memo::InProgress) => {
                self.saw_cycle = true;
                return None;
            }
            None => {}
        }
        let prev_cycle = self.saw_cycle;
        self.saw_cycle = false;
        self.value_memo.insert(value, Memo::InProgress);
        let r = self.compute_value(value);
        if self.saw_cycle {
            self.value_memo.remove(&value);
        } else {
            self.value_memo.insert(value, Memo::Done(r));
            self.saw_cycle = prev_cycle;
        }
        r
    }

    fn compute_value(&mut self, value: ConstValueId) -> Option<bool> {
        #[cfg(test)]
        {
            self.value_visits += 1;
        }
        let ast = self.ast;
        match ast.consts.get(value) {
            ConstValue::Scalar(Scalar::Pointer { base, .. }) => match base {
                PtrBase::Decl(d) | PtrBase::Function(d) => self.decl(d),
                PtrBase::Temporary(t) => {
                    ast.decls.lifetime_extended(t).and_then(|l| self.decl(l.extending))
                }
                PtrBase::TypeInfo(t) => self.ty(t, false),
                PtrBase::Const(c) => opt_or(self.ty(ast.consts.ty(c), false), self.value(c)),
                PtrBase::StringLit { .. }
                | PtrBase::Label { .. }
                | PtrBase::LabelDiff { .. }
                | PtrBase::Absolute => Some(true),
            },
            ConstValue::Scalar(Scalar::MemberPtr { member, .. }) => {
                match ast.decls.get(member).kind() {
                    DeclKind::Field | DeclKind::IndirectField => {
                        ast.semantic_parent(member).and_then(|p| self.decl(p))
                    }
                    _ => self.decl(member),
                }
            }
            ConstValue::Scalar(Scalar::Reflection { id, .. }) => self.reflection(id),
            ConstValue::Scalar(_) => Some(false),
            ConstValue::Aggregate(img) => {
                let mut res = Some(false);
                for r in img.relocs {
                    res = opt_or(res, self.value(r.value));
                    if res == Some(true) {
                        return Some(true);
                    }
                }
                res
            }
        }
    }
}

/// Whether the instantiated pattern `from` of a variable template
/// specialization carries `[[clang::internal_linkage]]`.
fn var_spec_pattern_has_internal_attr(ast: &Ast, from: DeclId) -> bool {
    let f = ast.first(from);
    ast.has_internal_linkage_attr(f)
        || ast
            .template_info(f)
            .and_then(|i| i.pattern)
            .is_some_and(|p| ast.has_internal_linkage_attr(ast.first(p)))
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
                && !ast.has_written_out_of_class_member_def(first)
        }
        Some((TemplLinkKind::Specialization, _)) => ast.spec_info(first).is_some_and(|(_, s)| {
            matches!(
                s.kind,
                SpecKind::ImplicitInstantiation
                    | SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition
            ) || ast.class_scope_specialization_pattern(first).is_some()
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kiln_source::Loc;
    use kiln_source::symbol::Interner;

    use super::*;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::consts::{ByteImage, Reloc, UnionPath};
    use crate::decl::VarSpec;
    use crate::names::DeclName;
    use crate::types::{TargetTypes, TypeContext};

    fn new_ast() -> (Ast, Arc<Interner>) {
        let interner = Arc::new(Interner::new());
        let ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        (ast, interner)
    }

    fn ptr_scalar(ast: &mut Ast, ty: QualType, base: PtrBase) -> ConstValueId {
        ast.consts
            .push_scalar(Scalar::Pointer {
                ty,
                base,
                offset: 0,
                designated: None,
                past: false,
                unions: UnionPath::NONE,
            })
            .expect("push pointer scalar")
    }

    fn pair_agg(
        ast: &mut Ast,
        arr_ty: QualType,
        left: ConstValueId,
        right: ConstValueId,
    ) -> ConstValueId {
        let bytes = [0u8; 16];
        let relocs = [Reloc { at: 0, value: left }, Reloc { at: 8, value: right }];
        ast.consts
            .push_aggregate(ByteImage {
                ty: arr_ty,
                bytes: &bytes,
                relocs: &relocs,
                padding: &[],
                unions: &[],
            })
            .expect("push pair aggregate")
    }

    /// WP-4286: a 30-level shared `ConstValue::Aggregate` / `PtrBase::Const` DAG
    /// (the `reflect_constant_array` chain shape) must be visited in linear time
    /// by both `LinkageWalk::value_linkage` and `TuLocalWalk::value`, never `2^30`.
    #[test]
    fn value_linkage_and_tu_local_memoize_shared_const_dag() {
        const DEPTH: usize = 30;
        let (mut ast, interner) = new_ast();
        let tu = ast.tu;
        let name = |s: &str| DeclName::ident(interner.intern(s));

        let void_ptr = ast.types.pointer_to(QualType::new(QualType::VOID.ty(), 1));
        let ptr_ptr = ast.types.pointer_to(QualType::new(void_ptr.ty(), 1));
        let arr2_void_ptr = ast.types.constant_array(void_ptr, 2, None);
        let arr2_int = ast.types.constant_array(QualType::INT, 2, None);

        // 1. External leaf: `constexpr int a0[] = {1, 0};`
        let leaf_ext = ast
            .consts
            .push_aggregate(ByteImage {
                ty: arr2_int,
                bytes: &[1, 0, 0, 0, 0, 0, 0, 0],
                relocs: &[],
                padding: &[],
                unions: &[],
            })
            .expect("push external leaf");
        let mut p = ptr_scalar(&mut ast, void_ptr, PtrBase::Const(leaf_ext));
        for _ in 0..DEPTH {
            let agg = pair_agg(&mut ast, arr2_void_ptr, p, p);
            p = ptr_scalar(&mut ast, ptr_ptr, PtrBase::Const(agg));
        }

        let mut lw = LinkageWalk::new(&ast);
        assert_eq!(lw.value_linkage(p), Linkage::External);
        assert!(
            lw.value_visits <= 2 * DEPTH + 4,
            "expected linear visits for external DAG, got {}",
            lw.value_visits
        );

        let mut tw = TuLocalWalk::new(&ast);
        assert_eq!(tw.value(p), Some(false));
        assert!(
            tw.value_visits <= 2 * DEPTH + 4,
            "expected linear TU-local visits for external DAG, got {}",
            tw.value_visits
        );

        // 2. Internal leaf via `PtrBase::Temporary` (extending `static` vs external var).
        let static_var = AstBuilder::new(&mut ast).var(
            DeclHead::new(tu, name("s"), Loc::INVALID),
            QualType::INT,
            VarSpec::default().with_storage(VarStorage::Static),
            None,
        );
        let ext_var = AstBuilder::new(&mut ast).var(
            DeclHead::new(tu, name("e"), Loc::INVALID),
            QualType::INT,
            VarSpec::default(),
            None,
        );
        let static_tmp = AstBuilder::new(&mut ast).lifetime_extended_temporary(
            static_var,
            0,
            QualType::INT,
            Loc::INVALID,
        );
        let ext_tmp = AstBuilder::new(&mut ast).lifetime_extended_temporary(
            ext_var,
            0,
            QualType::INT,
            Loc::INVALID,
        );

        // Build a 30-level DAG whose left branch is external and right branch reaches
        // the `static` temporary at the bottom: without memoization the external
        // left sub-DAG would be traversed exponentially before reaching the right leaf.
        let ext_tmp_ptr = ptr_scalar(&mut ast, void_ptr, PtrBase::Temporary(ext_tmp));
        let static_tmp_ptr = ptr_scalar(&mut ast, void_ptr, PtrBase::Temporary(static_tmp));
        let mut ext_chain = ext_tmp_ptr;
        for _ in 0..DEPTH {
            let agg = pair_agg(&mut ast, arr2_void_ptr, ext_chain, ext_chain);
            ext_chain = ptr_scalar(&mut ast, ptr_ptr, PtrBase::Const(agg));
        }
        let mixed_top = pair_agg(&mut ast, arr2_void_ptr, ext_chain, static_tmp_ptr);

        let mut lw2 = LinkageWalk::new(&ast);
        assert_eq!(lw2.value_linkage(mixed_top), Linkage::Internal);
        assert!(
            lw2.value_visits <= 2 * DEPTH + 6,
            "expected linear visits for mixed temp DAG, got {}",
            lw2.value_visits
        );

        let mut tw2 = TuLocalWalk::new(&ast);
        assert_eq!(tw2.value(mixed_top), Some(true));
        assert!(
            tw2.value_visits <= 2 * DEPTH + 6,
            "expected linear TU-local visits for mixed temp DAG, got {}",
            tw2.value_visits
        );
    }

    /// WP-4286: shared `TemplateParamObject` DAG must be visited in linear time
    /// by both `LinkageWalk` and `TuLocalWalk`.
    #[test]
    fn value_linkage_and_tu_local_memoize_shared_tpo_dag() {
        const DEPTH: usize = 30;
        let (mut ast, _interner) = new_ast();

        let void_ptr = ast.types.pointer_to(QualType::new(QualType::VOID.ty(), 1));
        let arr2_void_ptr = ast.types.constant_array(void_ptr, 2, None);

        let leaf_agg = ast
            .consts
            .push_aggregate(ByteImage {
                ty: arr2_void_ptr,
                bytes: &[0u8; 16],
                relocs: &[],
                padding: &[],
                unions: &[],
            })
            .expect("push leaf agg");
        let mut cur_tpo = AstBuilder::new(&mut ast).template_param_object(arr2_void_ptr, leaf_agg);

        for _ in 0..DEPTH {
            let p = ptr_scalar(&mut ast, void_ptr, PtrBase::Decl(cur_tpo));
            let agg = pair_agg(&mut ast, arr2_void_ptr, p, p);
            cur_tpo = AstBuilder::new(&mut ast).template_param_object(arr2_void_ptr, agg);
        }

        assert_eq!(ast.linkage(cur_tpo), Linkage::External);
        assert_eq!(ast.is_tu_local(cur_tpo), Some(false));

        let mut lw = LinkageWalk::new(&ast);
        assert_eq!(lw.entity_ref_linkage(cur_tpo), Linkage::External);
        assert!(
            lw.value_visits <= 2 * DEPTH + 4,
            "expected linear visits for TPO DAG, got {}",
            lw.value_visits
        );

        let mut tw = TuLocalWalk::new(&ast);
        assert_eq!(tw.decl(cur_tpo), Some(false));
        assert!(
            tw.value_visits <= 2 * DEPTH + 4,
            "expected linear TU-local visits for TPO DAG, got {}",
            tw.value_visits
        );
    }
}
