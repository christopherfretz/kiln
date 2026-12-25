//! Whether a variable declaration is a definition ([basic.def]/2), on the
//! finished unit (spec/ast.md §29.1; WP-3851). Sema, the constant
//! evaluator's notes and tooling clients share this one implementation.

use kiln_source::fx::FxHashSet;

use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, DefinitionBits, VarPlaceholder, VarStorage};
use crate::ids::{DeclId, QualType};
use crate::templates::SpecKind;
use crate::types::TypeView;

impl Ast {
    /// Whether variable `v` is a static data member declared in its class
    /// (its semantic context is a class and its lexical context the same
    /// class), as opposed to an out-of-class redeclaration.
    pub fn is_in_class_static(&self, v: DeclId) -> bool {
        let Some(ctx) = self.decls.get(v).ctx() else { return false };
        self.decls.get(ctx).kind() == DeclKind::CXXRecord
            && self.decls.lexical_ctx(v).is_some_and(|l| self.first(l) == self.first(ctx))
    }

    /// Whether `v`, without an initializer and outside its class,
    /// redeclares a static data member whose in-class declaration is
    /// `inline` and `constexpr` ([depr.static.constexpr]).
    pub fn redundant_constexpr_member_redecl(&self, v: DeclId) -> bool {
        let first = self.first(v);
        first != v
            && self.decls.var(v).is_some_and(|x| x.init.is_none())
            && self.is_in_class_static(first)
            && self.decls.var(first).is_some_and(|x| x.spec.is_inline() && x.spec.is_constexpr())
    }

    /// Written definition selected for an instantiation of a static member
    /// variable template that is listed in its class ([temp.inst]/7).
    /// Its synthesized lexical context is the class even when the pattern
    /// supplying the definition is at namespace scope.
    pub fn out_of_line_var_instantiation(&self, v: DeclId) -> Option<DeclId> {
        let var = self.decls.var(v)?;
        let (_, info) = self.spec_info(v)?;
        if !matches!(
            info.kind,
            SpecKind::ImplicitInstantiation | SpecKind::ExplicitInstantiationDefinition
        ) || !self.is_in_class_static(v)
            || self.is_in_class_static(info.from)
        {
            return None;
        }
        let pattern = self.decls.var(info.from)?;
        // [basic.def]/2, [class.static.data]: an out-of-class partial
        // specialization can define zero-initialized storage. A pattern
        // with an initializer must have instantiated it on this reference.
        if pattern.init.is_some() && var.init.is_none() {
            return None;
        }
        self.is_var_definition(info.from).then_some(info.from)
    }

    /// Whether variable declaration `v` is a definition ([basic.def]/2;
    /// clang `VarDecl::isThisDeclarationADefinition`, a tentative
    /// definition counting as a definition). False for a declaration that
    /// is not a variable.
    ///
    /// - A static data member declared in its class is a definition only
    ///   when `inline` (`constexpr` implies `inline`; /2.4).
    /// - An out-of-class redeclaration without an initializer of a static
    ///   data member defined in its class with `constexpr` is not (/2.5,
    ///   [depr.static.constexpr]).
    /// - An explicit specialization of a static data member without an
    ///   initializer is not ([temp.expl.spec]/14).
    /// - `extern` (or the declaration directly in a braceless
    ///   `extern "C"`, [dcl.link]/8) without an initializer is not, unless
    ///   that declaration itself carries `selectany` (clang; WP-1745).
    /// - Every other variable declaration is, including a C file-scope
    ///   tentative definition (C [6.9.2]/2) and a block-scope variable.
    pub fn is_var_definition(&self, v: DeclId) -> bool {
        if self.is_in_class_static(v) {
            return self.decls.var(v).is_some_and(|x| x.spec.is_inline())
                || self.out_of_line_var_instantiation(v).is_some();
        }
        if self.redundant_constexpr_member_redecl(v) {
            return false;
        }
        if self.is_member_spec_declaration(v) {
            return false;
        }
        if self.decls.get(v).misc().expl_inst_directive() {
            return false;
        }
        let ext = |x: &crate::decl::VarData| {
            (x.spec.storage() == VarStorage::Extern || self.decls.is_single_line_linkage(v))
                && !self.has_own_selectany(v)
        };
        self.decls.var(v).is_some_and(|x| !ext(x) || x.init.is_some())
    }

    /// Whether variable declaration `v` declares an inline variable, as
    /// the standard has it: declared `inline` ([dcl.inline]/1), or, from
    /// C++17, a static data member "declared with the `constexpr` or
    /// `consteval` specifier on its first declaration" ([dcl.constexpr]/1
    /// as amended by CWG 2531, a DR). False for a declaration that is not a
    /// variable. `inline` implied by `constexpr` on a later declaration only
    /// (`struct N { static const int y; }; constexpr int N::y = 2;`) does not
    /// count: clang 19 and 22 and GCC still make that definition inline
    /// (`weak_odr`; the bits follow clang), the query follows the standard.
    /// The first declaration decides ([`Self::entity_first`]): for an
    /// instantiation of a member variable template, the first declaration
    /// of the selected partial specialization or the primary template's
    /// in-class declaration; for an explicit specialization of a variable
    /// template, the specialization itself (`template <> constexpr int
    /// M::m<int> = 5;` is inline whatever the template's declaration says);
    /// for an explicit specialization of a member of a class template, the
    /// instantiated in-class declaration, so `template <> constexpr int
    /// S<char>::x = 5;` after `static const int x;` in the class is not
    /// inline.
    ///
    /// `VarSpec::is_inline` follows clang instead: an implicitly
    /// instantiated static data member or variable template specialization
    /// whose initializer is not instantiated yet is declared without
    /// `inline`, which comes with the initializer (clang
    /// `InstantiateVariableInitializer`). Such a declaration answers from
    /// the declaration it was instantiated from, through
    /// [`Self::instantiated_from`] (a member variable template's
    /// specialization through each level). An explicit specialization
    /// written by the user answers from its own bits, under the
    /// first-declaration rule above, as every declaration that was not
    /// instantiated does. Nothing is instantiated: the
    /// answer reads only the finished unit, and the language mode is in
    /// the patterns' own bits (a C++14 `constexpr` member is not inline).
    /// Wherever the initializer was instantiated, or the declaration is
    /// not an instantiation, it equals `VarSpec::is_inline`, except on a
    /// declaration made `constexpr` after a first declaration that is not
    /// (above: a definition, including an instantiated out-of-class
    /// definition, a member variable template's specialization, or an
    /// explicit specialization; spec/ast.md §29.7, WP-5175, WP-5190).
    pub fn is_inline_variable(&self, v: DeclId) -> bool {
        let mut d = v;
        // A chain of instantiations is as deep as the nesting of
        // templates; the bound only guards a malformed link cycle.
        for _ in 0..64 {
            let Some(x) = self.decls.var(d) else { return false };
            if x.spec.is_inline() && self.inline_counts(d, x.spec) {
                return true;
            }
            match self.inline_pattern(d) {
                Some(p) if p != d => d = p,
                _ => return false,
            }
        }
        false
    }

    /// Whether `inline` in declaration `d`'s bits `spec` makes it an inline
    /// variable ([`Self::is_inline_variable`]): written on `d`, inherited
    /// from a declaration of the entity that wrote it, or implied by
    /// `constexpr` on the entity's first declaration
    /// ([`Self::entity_first`]; [dcl.constexpr]/1, CWG 2531). Implied by
    /// `constexpr` on `d` alone, when the first declaration is not
    /// `constexpr`, it does not.
    fn inline_counts(&self, d: DeclId, spec: crate::decl::VarSpec) -> bool {
        let written = |e: DeclId| {
            self.decls.var(e).is_some_and(|x| x.spec.is_inline() && !x.spec.is_inline_implied())
        };
        !spec.is_inline_implied()
            || self.decls.var(self.entity_first(d)).is_some_and(|x| x.spec.is_constexpr())
            || self.redecls_of(d).any(written)
    }

    /// The first declaration of the entity variable declaration `d`
    /// declares, as [dcl.constexpr]/1 reads it: for an implicit or explicit
    /// instantiation of a variable template, or the pattern of one, the
    /// first declaration of the selected partial specialization or the
    /// pattern of the primary template's first declaration. A variable
    /// template's explicit specialization is an entity of its own, so the
    /// specialization is the first declaration. For an explicit
    /// specialization of a member of a class template, the instantiated
    /// in-class declaration it redeclares; else `first(d)`.
    fn entity_first(&self, d: DeclId) -> DeclId {
        use crate::templates::SpecKind;
        let first = self.first(d);
        let template = match self.spec_info(first) {
            // An explicit specialization of a variable template is an
            // entity of its own, declared first by itself (clang: no
            // previous declaration); an implicit instantiation before it
            // makes it ill-formed ([temp.expl.spec]/7).
            Some((_, s)) if s.kind == SpecKind::ExplicitSpecialization => None,
            Some((_, s)) if self.partial_spec_info(s.from).is_some() => {
                return self.first(s.from);
            }
            Some((_, s))
                if crate::templates::is_template_kind(self.decls.get(s.template).kind()) =>
            {
                Some(s.template)
            }
            _ => self.described_template(first),
        };
        template
            .and_then(|t| self.template_info(self.first(t)))
            .and_then(|i| i.pattern)
            .map_or(first, |p| self.first(p))
    }

    /// The declaration implicit instantiation `v` takes `inline` from when
    /// its initializer is instantiated ([`Self::is_inline_variable`]):
    /// `None` for an explicit specialization or a declaration that is not
    /// instantiated. A variable template specialization whose definition is
    /// not instantiated yet links to the template, whose pattern it is
    /// instantiated from.
    fn inline_pattern(&self, v: DeclId) -> Option<DeclId> {
        use crate::templates::SpecKind;
        let first = self.first(v);
        if self
            .member_spec_info(first)
            .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
        {
            return None;
        }
        if let Some((_, s)) = self.spec_info(first) {
            let from_template = crate::templates::is_template_kind(self.decls.get(s.from).kind());
            // Written by the user, an explicit specialization answers
            // from its own bits; one instantiated from a
            // class-scope explicit specialization of the pattern class
            // ([temp.expl.spec]/2, CWG 727) answers from that one.
            if s.kind == SpecKind::ExplicitSpecialization && (s.from == first || from_template) {
                return None;
            }
            if from_template {
                return self.template_info(s.from).and_then(|i| i.pattern);
            }
        }
        // The pattern of a member variable template of a class template
        // specialization is declared without its initializer, so without
        // `inline`, for good: it answers from the pattern of the member
        // template it was instantiated from.
        if let Some(t) = self.described_template(first) {
            return self
                .instantiated_from(t)
                .filter(|&from| from != t)
                .and_then(|from| self.template_info(from))
                .and_then(|i| i.pattern);
        }
        self.instantiated_from(v)
    }

    /// The variables whose definition Sema instantiated for a use and
    /// recorded for code generation: at the end of the translation unit, or
    /// at a reference before that. First declarations.
    pub fn handed_over_vars(&self) -> FxHashSet<DeclId> {
        let at_references = self.templates.ref_var_insts().iter().map(|(_, _, v)| v);
        let defs = self.templates.end_of_tu_defs().iter().chain(at_references);
        defs.map(|&d| self.first(d)).filter(|&d| self.decls.var(d).is_some()).collect()
    }

    /// Whether `v` is an implicit variable template specialization whose
    /// definition this unit did not instantiate ([temp.inst]/4, /7): it
    /// was named, but never in a way that requires its definition
    /// (`sizeof(v<4>)`), so nothing makes the unit define it. clang says
    /// so with `VarTemplateSpecializationDecl::IsCompleteDefinition`, which
    /// only `InstantiateVariableDefinition` sets. `handed_over` is
    /// [`Self::handed_over_vars`]: it tells a definition without an
    /// initializer expression (`template<int> int v;`) from a declaration.
    ///
    /// [`Self::is_var_definition`] answers for the declaration's form, so
    /// it is `true` for such a specialization outside a class
    /// (spec/ast.md §29.1; WP-5674).
    pub fn is_uninstantiated_var_spec(&self, v: DeclId, handed_over: &FxHashSet<DeclId>) -> bool {
        let first = self.first(v);
        self.spec_info(first).is_some_and(|(_, s)| s.kind == SpecKind::ImplicitInstantiation)
            && !handed_over.contains(&first)
            && self.redecls_of(first).all(|r| self.decls.var(r).is_some_and(|x| x.init.is_none()))
    }

    /// Whether `v` is an implicit variable template specialization that is
    /// only named: nothing makes this unit define it. As
    /// [`Self::is_uninstantiated_var_spec`], or its type has a placeholder:
    /// then Sema instantiates the initializer where `v` is first named, for
    /// the type ([dcl.spec.auto.general]/11), but an unevaluated operand
    /// (`decltype(v<int>)`) and a discarded statement use no definition
    /// ([basic.def.odr], [temp.inst]/7; WP-6004). Code generation still
    /// makes the definition if a function that is emitted refers to `v`.
    pub fn is_only_named_var_spec(&self, v: DeclId, handed_over: &FxHashSet<DeclId>) -> bool {
        let first = self.first(v);
        self.is_uninstantiated_var_spec(v, handed_over)
            || self.spec_info(first).is_some_and(|(_, s)| s.kind == SpecKind::ImplicitInstantiation)
                && self.var_type_deduced_from_init(first)
                && !self.decls.get(first).has(DeclFlags::USED)
                && !handed_over.contains(&first)
    }

    /// Whether the type of `v` was deduced from its initializer: `auto` and
    /// `decltype(auto)`, or a class template's name without its arguments
    /// (`W v(1);`, [dcl.type.class.deduct]), which is no
    /// [`VarPlaceholder`] and stays in the type.
    pub fn var_type_deduced_from_init(&self, v: DeclId) -> bool {
        self.decls.var(v).is_some_and(|x| x.spec.placeholder() != VarPlaceholder::None)
            || self.decls.get(v).ty().is_some_and(|t| {
                matches!(self.types.view(t.ty()), TypeView::DeducedTemplateSpecialization { .. })
            })
    }

    /// Whether a variable of type `t` cannot be defined without an
    /// initializer whatever its class says: a reference, or a `const`
    /// object of non-class type or an array of them ([dcl.init.general]/7).
    pub fn requires_initializer(&self, t: QualType) -> bool {
        let mut e = t;
        while let Some(x) = self.types.element(e) {
            e = x;
        }
        self.types.is_reference(t)
            || (self.types.effective_quals(t).is_const() && self.types.as_record(e).is_none())
    }

    /// Whether `v` is a declaration only: [`Self::is_uninstantiated_var_spec`]
    /// and its definition would initialize it, with the initializer of the
    /// pattern or with a default constructor, so that a definition made
    /// from `v` as it is would be an empty copy of the variable. Without
    /// one the zero-initialized storage is the whole definition: Kiln
    /// provides it for `template<class T> int Partial::n<T*>;` at a use,
    /// although Sema instantiates nothing (spec/ast.md §29.1).
    pub fn is_declared_only_var_spec(&self, v: DeclId, handed_over: &FxHashSet<DeclId>) -> bool {
        if !self.is_uninstantiated_var_spec(v, handed_over) {
            return false;
        }
        let constructed = |mut t: QualType| {
            while let Some(e) = self.types.element(t) {
                t = e;
            }
            self.types.as_record(t).and_then(|c| self.definition(c)).is_some_and(|c| {
                self.decls.record(c).is_some_and(|r| {
                    !r.defn.contains(DefinitionBits::TRIVIAL_DEFAULT_CTOR)
                        || r.defn.contains(DefinitionBits::NONTRIVIAL_DEFAULT_CTOR)
                })
            })
        };
        let initialized = self.spec_info(self.first(v)).is_some_and(|(_, s)| {
            self.redecls_of(s.from)
                .filter_map(|r| self.decls.var(r)?.init)
                .any(|i| !self.is_trivial_default_construction(i))
        });
        initialized
            || self
                .decls
                .get(v)
                .ty()
                .is_some_and(|t| self.requires_initializer(t) || constructed(t))
    }

    /// Whether local variable `d` has static or thread storage duration
    /// (a function-local `static` or `thread_local`; [basic.stc.thread]/1:
    /// block-scope `thread_local` without `extern` implies `static`).
    pub fn is_static_local(&self, d: DeclId) -> bool {
        self.is_function_local(d)
            && self.decls.var(d).is_some_and(|v| {
                v.spec.storage() == VarStorage::Static
                    || (v.spec.storage() == VarStorage::None
                        && v.spec.tls() != crate::decl::TlsKind::None)
            })
    }

    /// Whether `d` is declared in a function body: its semantic contexts
    /// reach a function before a namespace or the translation unit.
    pub fn is_function_local(&self, d: DeclId) -> bool {
        let mut c = self.decls.get(d).ctx();
        while let Some(x) = c {
            match self.decls.get(x).kind() {
                k if k.is_function() => return true,
                DeclKind::TranslationUnit | DeclKind::Namespace => return false,
                _ => c = self.decls.get(x).ctx(),
            }
        }
        false
    }
}
