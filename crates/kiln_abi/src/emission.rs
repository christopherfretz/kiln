//! Where a function's definition and a class's vtable are emitted, on
//! the finished unit (spec/abi.md "Emission query", WP-3867).
//!
//! [`EmissionQuery::fn_emission`] and [`EmissionQuery::vtable_emission`]
//! answer, for a function or a dynamic class, whether this translation
//! unit's object file defines its symbol always, defines it when the unit
//! uses it, expects it from another object file, has no symbol for it, or
//! cannot tell (a closed list of reasons; the query fails closed).
//!
//! Code generation decides linkage through the same steps ([`Emit`]):
//! `kiln_codegen`'s `fn_def_linkage`, `set_def_linkage`,
//! `discardable_fn`, `is_explicit_inst_declaration` and `vtable_linkage`
//! are matches over [`Emit::definition`], [`Emit::elsewhere_reason`] and
//! [`Emit::vtable`], and it keeps an unused definition when
//! [`Emit::retained`] holds. Whether a discardable definition is emitted
//! depends on what the unit uses; a differential test over the corpus
//! compares the answers with the emitted symbols and their linkage.

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{
    ConstexprKind, DeclFlags, DeclKind, Defaulted, FnSpec, FnStorage, FriendKind, TemplLinkKind,
};
use kiln_ast::ids::DeclId;
use kiln_ast::templates::SpecKind;

use crate::mangle;

mod const_or_pure;
mod local_classes;
mod modules;
mod variables;
pub use const_or_pure::ConstOrPure;
pub use local_classes::{EarlyLocalClass, anonymous_class, early_local_class};
pub use variables::VariableInstantiation;

/// The command-line inputs of the emission rules. Optimization does not
/// count: an `available_externally` copy is still `Elsewhere`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmissionOpts {
    /// The unit is C (C99 inline semantics), not C++.
    pub c: bool,
    /// `-fgnu89-inline` (or a C standard before C99): GNU `extern inline`.
    pub gnu89_inline: bool,
    /// `-fclang-compat` major version (defaults to 22).
    pub clang_compat: u32,
}

impl Default for EmissionOpts {
    fn default() -> Self {
        Self { c: false, gnu89_inline: false, clang_compat: 22 }
    }
}

/// The answer of the emission query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Emission {
    /// This unit's object file defines the symbol, used or not.
    Always(Always),
    /// This unit's object file defines the symbol when the unit uses it
    /// (a discardable definition, emitted on first use).
    OnUse(OnUse),
    /// The definition is expected in another object file: this unit
    /// only references the symbol (or emits an `available_externally`
    /// copy at `-O1` and up, which defines nothing).
    Elsewhere(Elsewhere),
    /// The declaration has no symbol.
    NoSymbol(NoSymbol),
    /// Not provably one of the answers above (a closed list).
    Unknown(Unknown),
}

/// Why a definition is always emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Always {
    /// A strong (`external`) definition.
    Strong,
    /// A `weak_odr` definition, including explicit instantiation definitions
    /// ([temp.explicit]/10) and exported thread-local wrappers.
    WeakOdr,
    /// A `weak` definition (GNU `weak`, not inline): another object
    /// file's strong definition overrides it at link time.
    Weak,
    /// A definition GNU `used`, `constructor` or `destructor` keeps
    /// although the unit may not use it (clang `DeclMustBeEmitted`); its
    /// linkage is [`Emit::definition`]'s. `retain` alone does not keep
    /// an unused definition (clang 19 drops `[[gnu::retain]] static int
    /// f()`).
    Retained,
}

/// Why a definition is emitted on use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OnUse {
    /// A wrapper for a discardable TLS definition, emitted as `weak_odr` on demand.
    WeakOdr,
    /// An inline function (or a vtable whose key function is inline, or
    /// a class without a key function), or a client-side TLS wrapper for
    /// storage supplied elsewhere, `linkonce_odr`.
    Inline,
    /// Explicitly defaulted on its first declaration, or implicitly
    /// declared: defined where odr-used ([dcl.fct.def.default]/5), inline
    /// ([class.default.ctor]/1, [class.copy.ctor]/10, [class.dtor]/7), so
    /// an explicit instantiation declaration does not suppress it
    /// ([temp.explicit]/12).
    NotUserProvided,
    /// An implicit instantiation ([temp.inst]), `linkonce_odr`.
    ImplicitInstantiation,
    /// Internal linkage (or a type without linkage): local to the object.
    Internal,
    /// The vtable of a class attached to the named module, defined in
    /// a module implementation unit (`module M;`) that does not define
    /// its key function: `external`, emitted where this unit uses it (as
    /// clang 19 and 22; one whose key function this unit defines, or an
    /// interface or partition unit's, is `Always(Strong)`, spec/modules.md
    /// §7).
    ModuleImplementation,
}

/// Why the definition is expected in another object file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Elsewhere {
    /// No definition in this unit.
    NoDefinition,
    /// A pure virtual function without a definition.
    PureNoBody,
    /// Under an explicit instantiation declaration ([temp.explicit]/14).
    ExplicitInstDeclaration,
    /// A C++ `gnu_inline` function (the library defines it).
    GnuInline,
    /// A C inline definition that is not externally visible (C 6.7.4).
    CInlineDefinition,
    /// Owned by an imported named-module unit, whose object defines it.
    ImportedModuleUnit,
    /// A vtable whose key function is not defined here (Itanium 5.2.3).
    KeyFunctionElsewhere,
}

/// Why a declaration has no symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoSymbol {
    /// A substitution whose declaration never formed.
    FailedSubstitution,
    /// An implicit specialization formed only as an unused declaration.
    DeclarationOnly,
    /// A deleted function.
    Deleted,
    /// An immediate (`consteval` or escalated) function.
    Immediate,
    /// A templated entity: only its specializations have symbols.
    Dependent,
    /// A compiler builtin (`__builtin_*`).
    Builtin,
    /// A class without a vtable.
    NotDynamic,
    /// A class not defined in this unit.
    Incomplete,
}

/// The closed list of reasons the query cannot answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unknown {
    /// The declaration is invalid (or not a function / class).
    Invalid,
    /// A template instantiation whose pattern is not recorded.
    NoTemplateLink,
    /// `alias`, `ifunc`, `weakref` or function multiversioning.
    Attribute,
    /// The owning module unit is not recorded.
    Module,
    /// The linkage record cannot certify the defaulted operation through
    /// an anonymous struct or union. This does not affect code generation.
    AnonymousSubobject,
}

/// The emission query on the finished unit.
pub trait EmissionQuery {
    /// Where function `f`'s definition is emitted (any redeclaration).
    fn fn_emission(&self, f: DeclId, o: EmissionOpts) -> Emission;
    /// Where class `class`'s vtable group (vtable, VTT, construction
    /// vtables, external `type_info`) is emitted (any redeclaration).
    fn vtable_emission(&self, class: DeclId, o: EmissionOpts) -> Emission;
    /// Whether function `f`'s symbol is named by its class's vtable: it
    /// is virtual, not pure and not deleted.
    fn vtable_names(&self, f: DeclId) -> bool;
}

impl EmissionQuery for Ast {
    fn fn_emission(&self, f: DeclId, o: EmissionOpts) -> Emission {
        Emit::new(self, o).function(f)
    }

    fn vtable_emission(&self, class: DeclId, o: EmissionOpts) -> Emission {
        Emit::new(self, o).class(class)
    }

    fn vtable_names(&self, f: DeclId) -> bool {
        self.decls.function(self.first(f)).is_some()
            && !self.redecls_of(f).any(|r| {
                self.decls.function(r).is_some_and(|x| x.spec.is_pure() || x.spec.is_deleted())
            })
            && self
                .redecls_of(f)
                .any(|r| self.decls.function(r).is_some_and(|x| x.spec.is_virtual()))
    }
}

/// The emission rules: the query and code generation's linkage
/// decisions, which call these steps directly.
#[derive(Clone, Copy)]
pub struct Emit<'a> {
    ast: &'a Ast,
    o: EmissionOpts,
}

impl std::fmt::Debug for Emit<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Emit").field("o", &self.o).finish_non_exhaustive()
    }
}

impl<'a> Emit<'a> {
    /// The rules over `ast` with options `o`.
    pub fn new(ast: &'a Ast, o: EmissionOpts) -> Self {
        Self { ast, o }
    }

    /// The tree the rules look at.
    #[must_use]
    pub fn ast(&self) -> &'a Ast {
        self.ast
    }

    // ---- the query -----------------------------------------------------

    /// [`EmissionQuery::fn_emission`]: the first matching rule of
    /// spec/abi.md "Emission query" (functions).
    pub fn function(&self, f: DeclId) -> Emission {
        let ast = self.ast;
        let first = ast.first(f);
        if ast.decls.function(first).is_none()
            || ast.redecls_of(first).any(|r| ast.decls.get(r).has(DeclFlags::INVALID))
        {
            return Emission::Unknown(Unknown::Invalid);
        }
        let spec_any = |p: &dyn Fn(FnSpec) -> bool| {
            ast.redecls_of(first).any(|r| ast.decls.function(r).is_some_and(|x| p(x.spec)))
        };
        // One dependent redeclaration does not make the function dependent:
        // a block-scope declaration in a template redeclares a function of
        // the enclosing namespace ([basic.link]/6), and a qualified friend
        // declaration in a class template its target. All of them do: a
        // friend that a class template defines is not templated by its context.
        if ast.redecls_of(first).all(|r| ast.decls.get(r).has(DeclFlags::DEPENDENT_CTX))
            || self.is_templated(first)
        {
            return Emission::NoSymbol(NoSymbol::Dependent);
        }
        // A member of a closure type whose lambda never got its body: one
        // a pack expansion's probe began and threw away
        // (spec/sema-templates.md §5.7.3). Nothing names it.
        if ast.decls.get(first).ctx().is_some_and(|c| {
            ast.decls.record(c).and_then(|r| r.lambda).is_some_and(|l| {
                ast.definition(c).is_none() || ast.exprs.lambdas.get(l).body.is_none()
            })
        }) {
            return Emission::NoSymbol(NoSymbol::Incomplete);
        }
        if ast.decls.builtin_id(first).is_some() && mangle::decl_name(ast, first).starts_with("__")
        {
            return Emission::NoSymbol(NoSymbol::Builtin);
        }
        if spec_any(&FnSpec::is_immediate) {
            return Emission::NoSymbol(NoSymbol::Immediate);
        }
        if spec_any(&FnSpec::is_deleted) {
            return Emission::NoSymbol(NoSymbol::Deleted);
        }
        if [
            AttrKind::ALIAS,
            AttrKind::IFUNC,
            AttrKind::WEAKREF,
            AttrKind::TARGET_CLONES,
            AttrKind::TARGET_VERSION,
            AttrKind::CPU_DISPATCH,
            AttrKind::CPU_SPECIFIC,
        ]
        .into_iter()
        .any(|k| self.has_fn_attr(first, k))
            || ast.is_multiversion(first)
        {
            return Emission::Unknown(Unknown::Attribute);
        }
        if self.unit_unrecorded(first) {
            return Emission::Unknown(Unknown::Module);
        }
        let def = self.fn_body(first);
        if def.is_some_and(|d| self.retained_here(first, d)) {
            return Emission::Always(Always::Retained);
        }
        // Internal, and defined here (or emitted with no body of its own);
        // one used but never defined is left undefined (rule 8).
        if self.fn_internal(first)
            && (def.is_some()
                || ast.closure_thunk(first).is_some()
                || ast.redecls_of(first).any(|r| {
                    ast.decls.function(r).is_some_and(|x| x.spec.defaulted() != Defaulted::No)
                })
                || self.is_instantiation(first)
                    && ast
                        .instantiated_from(first)
                        .is_some_and(|p| self.pattern_definition(p).is_some()))
        {
            return Emission::OnUse(OnUse::Internal);
        }
        if self.explicit_def_imported(first) == Some(true)
            || def.is_some_and(|d| self.owned_by_imported_unit(d) && !self.discardable_fn(d))
        {
            return Emission::Elsewhere(Elsewhere::ImportedModuleUnit);
        }
        if self.not_user_provided(first) {
            return Emission::OnUse(OnUse::NotUserProvided);
        }
        if let Some(why) = self.elsewhere_reason(first) {
            return Emission::Elsewhere(why);
        }
        let Some(def) = def else {
            // The conversion to function pointer and the static invoker of
            // a closure type: code generation synthesizes their bodies.
            if ast.closure_thunk(first).is_some() {
                return self.definition(first);
            }
            if self.is_instantiation(first) {
                return match ast.instantiated_from(first) {
                    None => Emission::Unknown(Unknown::NoTemplateLink),
                    Some(p) if self.pattern_definition(p).is_some() => {
                        Emission::OnUse(OnUse::ImplicitInstantiation)
                    }
                    Some(_) if spec_any(&FnSpec::is_pure) => {
                        Emission::Elsewhere(Elsewhere::PureNoBody)
                    }
                    Some(_) => Emission::Elsewhere(Elsewhere::NoDefinition),
                };
            }
            if spec_any(&FnSpec::is_pure) {
                return Emission::Elsewhere(Elsewhere::PureNoBody);
            }
            return Emission::Elsewhere(Elsewhere::NoDefinition);
        };
        self.definition(def)
    }

    /// [`EmissionQuery::vtable_emission`] (spec/abi.md "Emission query",
    /// classes).
    pub fn class(&self, rd: DeclId) -> Emission {
        let ast = self.ast;
        if !matches!(
            ast.decls.get(rd).kind(),
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
        ) {
            return Emission::Unknown(Unknown::Invalid);
        }
        let Some(def) = ast.definition(rd) else {
            return Emission::NoSymbol(NoSymbol::Incomplete);
        };
        if ast.decls.get(def).has(DeclFlags::INVALID) {
            return Emission::Unknown(Unknown::Invalid);
        }
        if ast.decls.get(def).has(DeclFlags::DEPENDENT_CTX) || self.is_templated(def) {
            return Emission::NoSymbol(NoSymbol::Dependent);
        }
        if !ast.decls.record(def).is_some_and(|r| r.defn.is_dynamic()) {
            return Emission::NoSymbol(NoSymbol::NotDynamic);
        }
        if self.unit_unrecorded(def) {
            return Emission::Unknown(Unknown::Module);
        }
        self.vtable(rd)
    }

    // ---- functions -----------------------------------------------------

    /// The answer for definition `d` of a function that is not under an
    /// explicit instantiation declaration (clang `GetGVALinkageForFunction`
    /// and `getLLVMLinkageForDeclarator` without `available_externally`):
    /// `OnUse(Internal)` (internal), `OnUse(NotUserProvided)`
    /// (`linkonce_odr`, even under an explicit instantiation definition,
    /// which does not instantiate it), `OnUse(ImplicitInstantiation |
    /// Inline)` (`linkonce_odr`, `weak` with GNU `weak`), `Always(Weak)`,
    /// `Always(WeakOdr)` (explicit instantiation definition) or
    /// `Always(Strong)` (external). Code generation's `fn_def_linkage`,
    /// `set_def_linkage` and `discardable_fn` are matches over it.
    pub fn definition(&self, d: DeclId) -> Emission {
        let first = self.ast.first(d);
        let eidef = self.is_explicit_inst_definition(first);
        if self.fn_internal(d) {
            Emission::OnUse(OnUse::Internal)
        } else if self.not_user_provided(first) {
            Emission::OnUse(OnUse::NotUserProvided)
        } else if !eidef && self.fn_is_inline(d) {
            Emission::OnUse(if self.is_implicit_instantiation(d) {
                OnUse::ImplicitInstantiation
            } else {
                OnUse::Inline
            })
        } else if self.ast.is_weak_decl(d) {
            Emission::Always(Always::Weak)
        } else if eidef {
            Emission::Always(Always::WeakOdr)
        } else {
            Emission::Always(Always::Strong)
        }
    }

    /// Whether function `first` is not user-provided: explicitly
    /// defaulted on its first declaration, or implicitly declared
    /// ([dcl.fct.def.default]/5). It is defined where odr-used, inline,
    /// and an explicit instantiation neither declares nor defines it
    /// ([temp.explicit]/12, /14; clang gives it `linkonce_odr`).
    pub fn not_user_provided(&self, first: DeclId) -> bool {
        let ast = self.ast;
        matches!(
            ast.decls.function(first).map(|x| x.spec.defaulted()),
            Some(Defaulted::Explicit | Defaulted::Implicit)
        ) || ast.redecls_of(first).any(|r| {
            ast.decls.function(r).is_some_and(|x| x.spec.defaulted() == Defaulted::Implicit)
        })
    }

    /// Whether function `first`, defined here by `def`, is kept although
    /// unused ([`Self::retained`]): its definition is not an imported
    /// unit's and not suppressed ([`Self::elsewhere_reason`]).
    fn retained_here(&self, first: DeclId, def: DeclId) -> bool {
        !self.owned_by_imported_unit(def)
            && self.retained(first)
            && self.explicit_def_imported(first) != Some(true)
            && self.elsewhere_reason(first).is_none()
    }

    /// Whether function `d` is kept although unused: GNU `used`,
    /// `constructor` / `destructor` with a priority that is not dependent,
    /// or an out-of-class `inline` key function of a non-internal class
    /// (clang `DeclMustBeEmitted`, WP-3951).
    pub fn retained(&self, d: DeclId) -> bool {
        use kiln_ast::attr::AttrNode;
        let ast = self.ast;
        self.has_fn_attr(d, AttrKind::USED)
            || ast.redecls_of(d).any(|r| {
                ast.lists.iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r)).any(|a| {
                    let a = ast.attrs.get(a);
                    matches!(a.kind, AttrKind::CONSTRUCTOR | AttrKind::DESTRUCTOR)
                        && a.flags & AttrNode::PRIORITY_DEPENDENT == 0
                })
            })
            || self.is_emitted_inline_key_function(d)
    }

    /// Whether `d` is an out-of-class `inline` key function of its class
    /// that must be emitted even when unused (Itanium C++ ABI §5.2.3, clang
    /// `ASTContext::DeclMustBeEmitted`, WP-3951): its class's vtable is
    /// emitted always (`Strong` or `Retained`), not `OnUse(Internal)`.
    pub fn is_emitted_inline_key_function(&self, d: DeclId) -> bool {
        let first = self.ast.first(d);
        if !self.ast.decls.function(first).is_some_and(|f| f.spec.is_virtual()) {
            return false;
        }
        let Some(c) = self.ast.decls.get(first).ctx() else { return false };
        let Some((k, Some(def))) = self.key_function(c) else { return false };
        self.ast.first(k) == first
            && self.fn_is_inline(def)
            && matches!(self.vtable(c), Emission::Always(Always::Strong | Always::Retained))
    }

    /// Whether code generation emits the function definition `d` when it
    /// comes to the declaration `d` is in, whatever uses it: of two such
    /// functions with a `constructor` or `destructor` attribute the one
    /// with the lower id is emitted first. The body is written,
    /// [`EmissionQuery::fn_emission`] is `Always`, and `d` is
    ///
    /// - a member of a namespace, a linkage specification or an export
    ///   block (an out-of-class member definition included), or
    /// - a member function in the body of a class that is such a member, is
    ///   nested in one, or is local to a function inside one.
    ///
    /// Two limits apply to `true`. A function with either attribute in
    /// a nested class of a local class defined out of line at block scope
    /// can be emitted only on use, or never. A C++ member can also give
    /// `true` when code generation ignores its `constructor` attribute.
    ///
    /// `false` promises nothing about the place: a use decides it (a friend
    /// defined in a class, an instantiation), or this rule does not say.
    #[must_use]
    pub fn emitted_at_definition(&self, d: DeclId) -> bool {
        let ast = self.ast;
        if !matches!(self.function(d), Emission::Always(_))
            || self.fn_body(ast.first(d)) != Some(d)
            || self.is_implicit_instantiation(d)
            || crate::odr_verify::made_by_instantiation(ast, d)
        {
            return false;
        }
        let kind = |x: DeclId| ast.decls.get(x).kind();
        let is_block = |x: DeclId| {
            matches!(
                kind(x),
                DeclKind::TranslationUnit
                    | DeclKind::Namespace
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            )
        };
        // Whether the walk over the members of `ctx` meets `x`: a friend's
        // declaration is in no such list.
        let is_listed = |ctx: DeclId, x: DeclId| {
            ast.decls.member_list(ctx).is_some_and(|l| l.last == Some(x))
                || ast.decls.members_after(ctx, Some(x)).next().is_some()
        };
        let Some(mut ctx) = ast.decls.lexical_ctx(d) else { return false };
        if is_block(ctx) {
            return is_listed(ctx, d);
        }
        if kind(d) != DeclKind::CXXMethod || kind(ctx) != DeclKind::CXXRecord || !is_listed(ctx, d)
        {
            return false;
        }
        // The local classes of a declaration are emitted after it, whatever
        // function they are in. Not through a closure: nothing lists its
        // class.
        for _ in 0..256 {
            let is_class = kind(ctx) == DeclKind::CXXRecord;
            if !(is_class && ast.closure_lambda(ctx).is_none() || kind(ctx).is_function()) {
                return false;
            }
            let Some(outer) = ast.decls.lexical_ctx(ctx) else { return false };
            if is_block(outer) {
                return is_listed(outer, ctx);
            }
            ctx = outer;
        }
        false
    }

    /// Whether definition `d` is discardable (emitted only where used):
    /// [`Self::definition`] is `OnUse`.
    pub fn discardable_fn(&self, d: DeclId) -> bool {
        matches!(self.definition(d), Emission::OnUse(_))
    }

    /// Why function `first` gets no definition here although it may have
    /// a body (clang `GVA_AvailableExternally`): under an explicit
    /// instantiation declaration (not explicitly defaulted on its first
    /// declaration: [dcl.fct.def.default]/5 defines it where odr-used, so
    /// the explicit instantiation does not provide it; libstdc++'s
    /// `extern template class __shared_ptr<filesystem::_Dir>` does not
    /// export `__shared_ptr(const __shared_ptr&) = default`), a C++ GNU
    /// inline function, or a C inline definition. A GNU `weak` function
    /// with a body is the exception: clang `getLLVMLinkageForDeclarator`
    /// tests `weak` before `GVA_AvailableExternally`, so the definition is
    /// `weak` and emitted where used, at every optimization level
    /// (`shouldEmitFunction` keeps any linkage but `available_externally`).
    pub fn elsewhere_reason(&self, first: DeclId) -> Option<Elsewhere> {
        if self.ast.is_weak_decl(first) && self.fn_body(first).is_some() {
            return None;
        }
        self.available_externally_reason(first)
    }

    /// Whether function `first` is clang `GVA_AvailableExternally`
    /// ([`Self::elsewhere_reason`] before the `weak` exception): its
    /// definition is never in a comdat (clang `shouldBeInCOMDAT`).
    pub fn is_available_externally_gva(&self, first: DeclId) -> bool {
        self.available_externally_reason(first).is_some()
    }

    fn available_externally_reason(&self, first: DeclId) -> Option<Elsewhere> {
        let defaulted = self
            .ast
            .decls
            .function(first)
            .is_some_and(|f| f.spec.defaulted() == Defaulted::Explicit);
        if !defaulted
            && self.ast.governing_explicit_inst_kind_compat(first, self.o.clang_compat)
                == Some(SpecKind::ExplicitInstantiationDeclaration)
        {
            Some(Elsewhere::ExplicitInstDeclaration)
        } else if self.is_gnu_inline_fn(first) {
            Some(Elsewhere::GnuInline)
        } else if self.c_inline_definition_only(first) {
            Some(Elsewhere::CInlineDefinition)
        } else {
            None
        }
    }

    /// The first redeclaration of function `first` with a body that is
    /// not a template pattern: the definition code generation emits.
    pub fn fn_body(&self, first: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        ast.redecls_of(first).find(|&r| {
            ast.decls.function(r).is_some_and(|f| {
                f.body.is_some() && !matches!(f.templ.get(), Some((TemplLinkKind::Pattern, _)))
            })
        })
    }

    /// Whether function `first` is a specialization or a member of one
    /// (not an explicit specialization), so its definition is
    /// instantiated from a pattern.
    fn is_instantiation(&self, first: DeclId) -> bool {
        let ast = self.ast;
        match ast.templ_link(first).get() {
            Some((TemplLinkKind::MemberOfSpecialization, i)) => {
                ast.templates
                    .member_spec(i)
                    .is_none_or(|m| m.kind != SpecKind::ExplicitSpecialization)
                    && !ast.has_written_out_of_class_member_def(first)
            }
            Some((TemplLinkKind::Specialization, _)) => {
                ast.spec_info(first).is_none_or(|(_, s)| {
                    s.kind != SpecKind::ExplicitSpecialization
                        || ast.class_scope_specialization_pattern(first).is_some()
                })
            }
            _ => false,
        }
    }

    /// The body supplying a would-be instantiation of pattern `p`, following
    /// its own origin if necessary. The concrete specialization can still
    /// have no body in the completed unit ([temp.inst]).
    pub fn pattern_definition(&self, p: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let mut cur = p;
        for _ in 0..16 {
            if let Some(r) = ast
                .redecls_of(cur)
                .find(|&r| ast.decls.function(r).is_some_and(|f| f.body.is_some()))
            {
                return Some(r);
            }
            cur = ast.instantiated_from(ast.first(cur))?;
        }
        None
    }

    /// Whether `d` is a templated entity ([temp.pre]/8): the pattern of a
    /// template or a partial specialization, or declared in one (an
    /// out-of-line member definition `template<class T> void A<T>::g()
    /// {}` is a member of `A`'s pattern). Templated entities are never
    /// emitted; only their instantiations are (clang `isDependentContext`
    /// in `EmitTopLevelDecl`).
    pub fn is_templated(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let mut c = Some(d);
        while let Some(x) = c {
            let n = ast.decls.get(x);
            if kiln_ast::templates::is_template_kind(n.kind()) {
                return true;
            }
            if matches!(
                ast.templ_link(x).get(),
                Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
            ) {
                return true;
            }
            if n.kind() == DeclKind::TranslationUnit {
                return false;
            }
            c = n.ctx();
        }
        false
    }

    /// Whether `d` is (a member of) an implicit template instantiation,
    /// which has vague (`linkonce_odr`) linkage.
    pub fn is_implicit_instantiation(&self, d: DeclId) -> bool {
        let ast = self.ast;
        let first = ast.first(d);
        match ast.templ_link(first).get() {
            Some((TemplLinkKind::MemberOfSpecialization, i)) => {
                // An explicitly specialized member is an ordinary
                // function (WP-106).
                if ast
                    .templates
                    .member_spec(i)
                    .is_some_and(|m| m.kind == SpecKind::ExplicitSpecialization)
                    || ast.has_written_out_of_class_member_def(first)
                {
                    return false;
                }
                // A function first declared by a friend declaration of a
                // class template specialization and defined outside the
                // class is an ordinary function ([class.friend]/6, WP-1620:
                // libc++'s `__get_ostream_file`).
                if ast.decls.get(first).misc().friend() != FriendKind::None
                    && ast.redecls_of(first).any(|r| {
                        ast.decls.function(r).is_some_and(|f| f.body.is_some())
                            && ast.decls.get(r).misc().friend() == FriendKind::None
                    })
                {
                    return false;
                }
                // A member excluded from its class's explicit
                // instantiation stays implicitly instantiated (clang
                // `InstantiateClassMembers` leaves its kind).
                ast.excluded_from_explicit_instantiation(first)
                    || self.enclosing_is_implicit_instantiation(ast.decls.get(first).ctx())
            }
            Some((TemplLinkKind::Specialization, _)) => {
                if ast.class_scope_specialization_pattern(first).is_some() {
                    // A class-scope explicit specialization instantiated
                    // with its enclosing class template (CWG 727) has vague
                    // linkage whenever it is not governed by an enclosing
                    // explicit instantiation: always for variables and
                    // (at clang-compat >= 22) for functions, or when the
                    // enclosing class is an implicit instantiation.
                    let governed_by_enclosing =
                        self.o.clang_compat < 22 && ast.decls.function(first).is_some();
                    !governed_by_enclosing
                        || ast.excluded_from_explicit_instantiation(first)
                        || self.enclosing_is_implicit_instantiation(ast.decls.get(first).ctx())
                } else {
                    ast.spec_info(first)
                        .is_some_and(|(_, s)| s.kind == SpecKind::ImplicitInstantiation)
                }
            }
            None => {
                ast.decls.get(first).kind() == DeclKind::CXXRecord
                    && ast.instantiated_from(first).is_some()
            }
            _ => false,
        }
    }

    /// Whether the enclosing class `ctx` of an instantiated member (or
    /// instantiated class-scope explicit specialization) is an implicit
    /// instantiation: walks up through nested instantiated class-scope
    /// explicit specializations (e.g. `O<char>::I<int>::J<double>`) and
    /// implicitly instantiated member classes (`O<char>::Inner`) to the
    /// governing enclosing specialization (`O<char>`). Stops at an
    /// enclosing function: an explicit instantiation of a function
    /// template or member function does not explicitly instantiate local
    /// classes or their member functions ([temp.explicit]/10, WP-4439).
    fn enclosing_is_implicit_instantiation(&self, mut ctx: Option<DeclId>) -> bool {
        let ast = self.ast;
        while let Some(c) = ctx {
            if !matches!(
                ast.decls.get(c).kind(),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
            ) {
                break;
            }
            if let Some((_, s)) = ast.spec_info(c) {
                if ast.class_scope_specialization_pattern(c).is_some() {
                    if ast.excluded_from_explicit_instantiation(c) {
                        return true;
                    }
                    ctx = ast.decls.get(c).ctx();
                    continue;
                }
                return s.kind == SpecKind::ImplicitInstantiation;
            }
            if let Some((_, m)) = ast.member_spec_info(c)
                && m.kind != SpecKind::ImplicitInstantiation
            {
                return false;
            }
            ctx = ast.decls.get(c).ctx();
        }
        true
    }

    /// Whether function `d` is inline for emission: in C++ an implicit
    /// instantiation or a function some redeclaration declares `inline`,
    /// implicitly inline or `constexpr`; in C an inline function that is
    /// internal or only an inline definition (an external one is a
    /// strong definition).
    pub fn fn_is_inline(&self, d: DeclId) -> bool {
        let ast = self.ast;
        if self.o.c {
            return self.c_inline_specified(d)
                && (self.fn_internal(d) || self.c_inline_definition_only(ast.first(d)));
        }
        self.is_implicit_instantiation(d)
            || ast.redecls_of(d).any(|r| {
                ast.decls.function(r).is_some_and(|f| {
                    f.spec.is_inline()
                        || f.spec.implicit_inline()
                        || f.spec.constexpr_kind() != ConstexprKind::None
                })
            })
    }

    /// Whether `d` is emitted with internal linkage
    /// ([`mangle::is_internal_symbol`]).
    pub fn fn_internal(&self, d: DeclId) -> bool {
        mangle::is_internal_symbol(self.ast, d)
    }

    /// Whether a redeclaration of `d` carries an attribute of kind `k`.
    pub fn has_fn_attr(&self, d: DeclId, k: AttrKind) -> bool {
        let ast = self.ast;
        ast.redecls_of(d).any(|r| {
            ast.lists
                .iter::<kiln_ast::AttrId>(ast.attrs.of_decl(r))
                .any(|a| ast.attrs.get(a).kind == k)
        })
    }

    /// Whether variable or function `first` is under an explicit
    /// instantiation definition, itself or through its enclosing class
    /// specialization ([temp.explicit]/10; clang `GVA_StrongODR`: the
    /// definition is emitted `weak_odr` in a comdat, even when unused).
    pub fn is_explicit_inst_definition(&self, first: DeclId) -> bool {
        self.ast.governing_explicit_inst_kind_compat(first, self.o.clang_compat)
            == Some(SpecKind::ExplicitInstantiationDefinition)
    }

    /// Whether the explicit instantiation definition that governs
    /// variable or function `first` was written in an imported
    /// named-module unit (spec/modules.md §7 "Explicit instantiations"):
    /// `Some(true)` there (that unit's object file defines it; this one
    /// declares it, even an inline function at -O1, as clang 22),
    /// `Some(false)` in this unit or in a header unit (this object
    /// defines it `weak_odr`, whoever created the specialization), `None`
    /// when no explicit instantiation definition governs it or modules are
    /// not in use. The unit is the one sema recorded when it ran the
    /// definition, else the owner of the specialization (a module file's
    /// own records).
    pub fn explicit_def_imported(&self, first: DeclId) -> Option<bool> {
        let m = &self.ast.modules;
        if !m.active {
            return None;
        }
        let (gov, kind) = self.ast.governing_explicit_inst_compat(first, self.o.clang_compat)?;
        if kind != SpecKind::ExplicitInstantiationDefinition {
            return None;
        }
        let unit = m.explicit_inst_def_unit(gov).unwrap_or_else(|| m.owner(gov).unit);
        Some(m.is_imported_named_unit(unit))
    }

    /// Whether definition `d` belongs to an imported named-module unit's
    /// object file (spec/modules.md §7): an explicitly instantiated
    /// specialization or member belongs to the unit holding its explicit
    /// instantiation definition ([`Self::explicit_def_imported`]), any
    /// other declaration to its owner.
    pub fn owned_by_imported_unit(&self, d: DeclId) -> bool {
        match self.explicit_def_imported(self.ast.first(d)) {
            Some(imported) => imported,
            None => self.ast.modules.is_imported_named_unit_decl(d),
        }
    }

    /// Whether modules are in use and `d`'s owning unit is not one the
    /// module table records.
    fn unit_unrecorded(&self, d: DeclId) -> bool {
        let m = &self.ast.modules;
        m.active && usize::from(m.owner(d).unit) >= m.units.len().max(1)
    }

    /// C: some declaration of function `d` is `inline`.
    fn c_inline_specified(&self, d: DeclId) -> bool {
        let ast = self.ast;
        ast.redecls_of(d).any(|r| ast.decls.function(r).is_some_and(|f| f.spec.is_inline()))
    }

    /// C: function `first`, with external linkage, has an inline
    /// definition that is not externally visible, so another translation
    /// unit provides the symbol (clang
    /// `FunctionDecl::isInlineDefinitionExternallyVisible` false;
    /// spec/landed/sema-conv/WP-1276.md "inline"). C99 ([6.7.4]/7): every
    /// file-scope declaration is `inline` and none `extern`. GNU89
    /// (`-fgnu89-inline`, before C99, or `gnu_inline`): the definition is
    /// `extern inline` and no declaration is `inline` without `extern`.
    pub fn c_inline_definition_only(&self, first: DeclId) -> bool {
        let ast = self.ast;
        if !self.o.c || self.fn_internal(first) || !self.c_inline_specified(first) {
            return false;
        }
        let spec = |r: DeclId| ast.decls.function(r).map(|f| f.spec);
        let ext = |s: FnSpec| s.storage() == FnStorage::Extern;
        let gnu = self.o.gnu89_inline || self.has_fn_attr(first, AttrKind::GNU_INLINE);
        if gnu {
            let def = ast
                .redecls_of(first)
                .find(|&r| ast.decls.function(r).is_some_and(|f| f.body.is_some()));
            let Some(def_spec) = def.and_then(spec) else { return false };
            if !(def_spec.is_inline() && ext(def_spec)) {
                return false;
            }
            return !ast
                .redecls_of(first)
                .any(|r| spec(r).is_some_and(|s| s.is_inline() && !ext(s)));
        }
        let file_scope = |r: DeclId| {
            ast.decls
                .lexical_ctx(r)
                .is_some_and(|c| ast.decls.get(c).kind() == DeclKind::TranslationUnit)
        };
        !ast.redecls_of(first)
            .filter(|&r| file_scope(r))
            .any(|r| spec(r).is_some_and(|s| !s.is_inline() || ext(s)))
    }

    /// clang `basicGVALinkageForFunction`'s GNU inline rule: in C++ an
    /// inline function with external linkage that carries `gnu_inline`
    /// (on any redeclaration; Sema keeps it only on an `inline`-specified
    /// one) has a definition that is not externally visible
    /// (`isInlineDefinitionExternallyVisible` is false in C++, with or
    /// without `extern`): another translation unit, typically the C
    /// library, provides the symbol (spec/codegen.md "GNU inline
    /// functions").
    pub fn is_gnu_inline_fn(&self, first: DeclId) -> bool {
        !self.o.c
            && self.ast.decls.function(first).is_some()
            && self.has_fn_attr(first, AttrKind::GNU_INLINE)
            && !self.fn_internal(first)
    }

    // ---- vtables -------------------------------------------------------

    /// clang `getVTableLinkage` / `isVTableExternal` (at `-O0`) for
    /// dynamic class `rd`, as an answer: `OnUse(Internal)`,
    /// `OnUse(ImplicitInstantiation | Inline | ModuleImplementation)`
    /// (`linkonce_odr`), `Always(Retained)` (`linkonce_odr`, always emitted),
    /// `Always(WeakOdr)`, `Always(Strong)`, or
    /// `Elsewhere(ExplicitInstDeclaration | ImportedModuleUnit |
    /// KeyFunctionElsewhere)` (an `external` declaration). Code
    /// generation's `vtable_linkage` is a match over it.
    pub fn vtable(&self, rd: DeclId) -> Emission {
        let first = self.ast.first(rd);
        if mangle::class_is_internal(self.ast, first) {
            return Emission::OnUse(OnUse::Internal);
        }
        // A member class's vtable follows the class that was completed.
        // Its members may acquire an explicit instantiation kind from
        // an enclosing class while the member class itself stays implicit.
        let implicit = self.ast.member_spec_info(first).map_or_else(
            || self.is_implicit_instantiation(first),
            |(_, m)| {
                m.kind == SpecKind::ImplicitInstantiation
                    && !self.ast.has_written_out_of_class_member_def(first)
            },
        );
        if implicit && self.ast.class_scope_specialization_pattern(first).is_none() {
            return Emission::OnUse(OnUse::ImplicitInstantiation);
        }
        // [temp.explicit]/14: `extern template` — the vtable is defined
        // by the explicit instantiation definition elsewhere.
        match self.vtable_explicit_inst_kind(first) {
            Some(SpecKind::ExplicitInstantiationDeclaration) => {
                return Emission::Elsewhere(Elsewhere::ExplicitInstDeclaration);
            }
            // Template instantiations have no key function (Itanium
            // 5.2.6); an explicit instantiation definition is `weak_odr`.
            Some(_) => return Emission::Always(Always::WeakOdr),
            None => {}
        }
        // clang `isVTableExternal`: the tables of a class attached to a
        // named module are emitted, strongly, only by the unit that
        // defines it (spec/modules.md §7). An interface or partition unit
        // defines them all; a module implementation unit those whose key
        // function it defines (clang 19 and 22, even when the definition
        // is a later `inline` one), and the others where used.
        if let Some(def) = self.module_attached_class(first) {
            return if self.ast.modules.owner(def).unit != 0 {
                Emission::Elsewhere(Elsewhere::ImportedModuleUnit)
            } else if self.ast.modules.units.is_empty() {
                Emission::Unknown(Unknown::Module)
            } else if self.unit_defines_module_vtables()
                || self.key_function(def).is_some_and(|(_, body)| body.is_some())
            {
                Emission::Always(Always::Strong)
            } else {
                Emission::OnUse(OnUse::ModuleImplementation)
            };
        }
        match self.key_function(rd) {
            None => Emission::OnUse(OnUse::Inline),
            Some((_, None)) => Emission::Elsewhere(Elsewhere::KeyFunctionElsewhere),
            // A key function defined in an imported unit's global module
            // fragment: that unit's object defines the tables (a
            // deviation from clang 22, which emits them in every importer
            // and not in the module unit; spec/modules.md §7).
            Some((_, Some(def))) if self.ast.modules.is_imported_named_unit_decl(def) => {
                Emission::Elsewhere(Elsewhere::ImportedModuleUnit)
            }
            Some((_, Some(def))) => {
                if self.fn_is_inline(def) {
                    Emission::Always(Always::Retained)
                } else {
                    Emission::Always(Always::Strong)
                }
            }
        }
    }

    /// The key function of `rd` and its definition in this translation
    /// unit, if any. Template patterns and instantiations have none
    /// (Itanium C++ ABI 5.2.6; clang `computeKeyFunction`); an instantiated
    /// class-scope explicit specialization (`O<char>::I<int>`) keeps its
    /// key function as an explicit specialization.
    pub fn key_function(&self, rd: DeclId) -> Option<(DeclId, Option<DeclId>)> {
        let ast = self.ast;
        let def = ast.definition(rd)?;
        if self.class_is_templated_or_instantiated(def)
            && ast.class_scope_specialization_pattern(def).is_none()
        {
            return None;
        }
        let &k = ast.decls.cold.key_function.get(def)?;
        let body =
            ast.redecls_of(k).find(|&r| ast.decls.function(r).is_some_and(|f| f.body.is_some()));
        Some((k, body))
    }

    /// Whether class `def` is a template pattern, is dependent, or is a
    /// (member) class instantiated from a template (any specialization
    /// kind but an explicit specialization).
    pub fn class_is_templated_or_instantiated(&self, def: DeclId) -> bool {
        let ast = self.ast;
        let n = ast.decls.get(def);
        if n.has(DeclFlags::DEPENDENT_CTX) || ast.described_template(def).is_some() {
            return true;
        }
        let first = ast.first(def);
        ast.spec_info(first).is_some_and(|(_, s)| {
            s.kind != SpecKind::ExplicitSpecialization
                || ast.class_scope_specialization_pattern(first).is_some()
        }) || ast.member_spec_info(first).is_some_and(|(_, m)| {
            m.kind != SpecKind::ExplicitSpecialization
                && !ast.has_written_out_of_class_member_def(first)
        }) || (ast.templ_link(first).get().is_none()
            && ast.decls.get(first).kind() == DeclKind::CXXRecord
            && ast.instantiated_from(first).is_some())
    }

    /// [`Self::class_explicit_inst_kind`] for the vtable and RTTI: a member
    /// class already defined when its enclosing class was explicitly
    /// instantiated by a definition keeps its implicit kind (Sema marks
    /// the member classes that instantiation defined; clang
    /// `InstantiateClassMembers`), so its vtable is emitted only if used.
    /// A class-scope explicit specialization is a boundary for vtable
    /// and RTTI emission. A member class inside it that has its own
    /// explicit instantiation kind still uses that kind.
    pub fn vtable_explicit_inst_kind(&self, first: DeclId) -> Option<SpecKind> {
        let ast = self.ast;
        match self.class_instantiation_kind(first, false) {
            Some(SpecKind::ExplicitInstantiationDefinition) => {
                let own = ast
                    .spec_info(first)
                    .map(|(_, s)| s.kind)
                    .or_else(|| ast.member_spec_info(first).map(|(_, m)| m.kind));
                (own == Some(SpecKind::ExplicitInstantiationDefinition))
                    .then_some(SpecKind::ExplicitInstantiationDefinition)
            }
            k => k,
        }
    }

    /// The explicit instantiation kind of class `first`, itself or as a
    /// member class of an explicitly instantiated class (the innermost
    /// non-implicit kind decides; `None` when implicit or explicitly
    /// specialized). An instantiated class-scope specialization reads
    /// its enclosing class's kind.
    pub fn class_explicit_inst_kind(&self, first: DeclId) -> Option<SpecKind> {
        self.class_instantiation_kind(first, true)
    }

    fn class_instantiation_kind(
        &self,
        first: DeclId,
        inherit_through_class_scope_specialization: bool,
    ) -> Option<SpecKind> {
        let ast = self.ast;
        let mut c = Some(first);
        while let Some(d) = c {
            if !matches!(
                ast.decls.get(d).kind(),
                DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
            ) {
                return None;
            }
            if ast.has_written_out_of_class_member_def(d) {
                return None;
            }
            let kind = ast
                .spec_info(d)
                .map(|(_, s)| s.kind)
                .or_else(|| ast.member_spec_info(d).map(|(_, m)| m.kind));
            match kind {
                Some(
                    k @ (SpecKind::ExplicitInstantiationDeclaration
                    | SpecKind::ExplicitInstantiationDefinition),
                ) => return Some(k),
                Some(SpecKind::ImplicitInstantiation | SpecKind::Undeclared) => {}
                Some(SpecKind::ExplicitSpecialization)
                    if inherit_through_class_scope_specialization
                        && ast.class_scope_specialization_pattern(d).is_some()
                        && !ast.excluded_from_explicit_instantiation(d) => {}
                _ => return None,
            }
            c = ast.decls.get(d).ctx();
        }
        None
    }

    /// Whether this unit is an interface or partition unit, which
    /// defines the vtables of the dynamic classes attached to its module
    /// whether or not it uses them (clang marks them used at the class's
    /// completion); a module implementation unit defines them with their
    /// key function, or where used ([`Self::vtable`]).
    pub fn unit_defines_module_vtables(&self) -> bool {
        use kiln_ast::modules::UnitKind;
        self.ast.modules.active
            && self.ast.modules.units.first().is_some_and(|u| {
                matches!(
                    u.kind,
                    UnitKind::Interface
                        | UnitKind::PartitionInterface
                        | UnitKind::PartitionImplementation
                )
            })
    }

    /// The definition of `rd` when it is a non-template class attached
    /// to a named module (its tables belong to the module's unit).
    pub fn module_attached_class(&self, rd: DeclId) -> Option<DeclId> {
        self.ast.definition(rd).filter(|&def| {
            self.ast.module_attachment(def).is_some()
                && !self.class_is_templated_or_instantiated(def)
        })
    }
}

/// A non-defining class or enumeration declaration takes no number
/// at its place in the member walk.
pub fn names_nothing_at_its_place(ast: &Ast, d: DeclId) -> bool {
    matches!(ast.decls.get(d).kind(), DeclKind::CXXRecord | DeclKind::Enum)
        && ast.definition(d) != Some(d)
}

/// Whether the declaration has a step in the order of emission.
pub fn has_numbering_step(ast: &Ast, d: DeclId) -> bool {
    let node = ast.decls.get(d);
    let kind = node.kind();
    let first = ast.first(d);
    let spec = ast
        .spec_info(first)
        .map(|(_, s)| s.kind)
        .or_else(|| ast.member_spec_info(first).map(|(_, m)| m.kind));
    (kind.is_function()
        || matches!(
            kind,
            DeclKind::Var
                | DeclKind::VarTemplateSpecialization
                | DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::Enum
        ))
        && !node.has(DeclFlags::IMPLICIT)
        && spec != Some(SpecKind::ImplicitInstantiation)
        && !names_nothing_at_its_place(ast, d)
}
