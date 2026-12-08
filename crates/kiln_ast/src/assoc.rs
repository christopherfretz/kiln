//! The associated namespaces, classes and enumerations of a type
//! ([basic.lookup.argdep]/3), on the finished unit (spec/ast.md §29.2;
//! WP-3851). Sema's argument-dependent lookup calls the same functions
//! after instantiating the associated class template specializations it
//! needs; tooling clients call [`associated_entities`] on the `Ast` alone.

use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, FriendKind};
use crate::ids::{ArgListId, DeclId, NnsId, QualType, TemplateNameId};
use crate::names::DeclName;
use crate::templates::SpecKind;
use crate::types::{ArgView, BuiltinType, Nns, TemplateName, TypeOfOperand, TypeView};
use kiln_source::symbol::Symbol;

/// The associated namespaces, classes and enumerations of one or more
/// types ([basic.lookup.argdep]/3), each a primary context / first
/// declaration, in discovery order.
#[derive(Default, Debug, Clone)]
pub struct AssocSet {
    /// Associated namespaces (primary contexts; the translation unit for
    /// the global namespace).
    pub namespaces: Vec<DeclId>,
    /// Associated classes (first declarations).
    pub classes: Vec<DeclId>,
    /// Associated enumerations (first declarations; /3.3, and
    /// `std::meta::operators` for `std::meta::info`, /3.1).
    pub enums: Vec<DeclId>,
    /// Classes whose direct enclosing class and (for specializations) own
    /// template arguments have been expanded (/3.2, WP-3730). Kept apart
    /// from `classes`, which also holds classes added only as enclosing
    /// classes or bases.
    expanded: Vec<DeclId>,
    /// Classes whose direct and indirect bases have been walked (WP-3730).
    bases_expanded: Vec<DeclId>,
    /// Whether per-namespace bringers are tracked (spec/ast.md §18.7.4,
    /// WP-3885). False by default so hot-path ADL pays nothing.
    track_bringers: bool,
    /// `(namespace_index, bringer_decl)` pairs in discovery order, deduplicated
    /// per pair; empty when `!track_bringers`.
    ns_bringers: Vec<(u32, DeclId)>,
}

impl AssocSet {
    /// Creates an empty set that also tracks, for each associated namespace,
    /// the associated entities that brought it ([basic.lookup.argdep]/3,
    /// spec/ast.md §18.7.4).
    pub fn with_bringers() -> AssocSet {
        AssocSet { track_bringers: true, ..AssocSet::default() }
    }

    /// True when per-namespace bringers are tracked on this set.
    #[inline]
    pub fn tracks_bringers(&self) -> bool {
        self.track_bringers
    }

    /// Returns the bringers for each namespace in [`Self::namespaces`], in
    /// discovery order (empty outer vector when `!self.tracks_bringers()`).
    pub fn bringers_by_namespace(&self) -> Vec<Vec<DeclId>> {
        if !self.track_bringers {
            return Vec::new();
        }
        let mut out = vec![Vec::new(); self.namespaces.len()];
        for &(idx, b) in &self.ns_bringers {
            if let Some(slot) = out.get_mut(idx as usize) {
                slot.push(b);
            }
        }
        out
    }
}

/// Bound on the type recursion (template arguments of template arguments
/// …); deeper parts add nothing. `add_type` with `depth` above it returns
/// at once, and each step into a component type or template argument adds
/// one.
pub const MAX_ASSOC_DEPTH: u32 = 64;

/// What `std::meta::info` associates ([basic.lookup.argdep]/3.1,
/// P2996R13): namespace `std::meta` (a primary context) and the
/// enumeration `std::meta::operators` when declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StdMeta {
    /// Namespace `std::meta` (primary context).
    pub ns: DeclId,
    /// `std::meta::operators`, if declared.
    pub operators: Option<DeclId>,
}

/// Whether `k` is a class kind (a class, a class template specialization
/// or partial specialization).
pub const fn is_class_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    )
}

/// The associated namespaces, classes and enumerations of type `t` on the
/// finished unit ([basic.lookup.argdep]/3).
///
/// For dependent types whose associated entities are guaranteed across every
/// specialization — such as a dependent class template specialization
/// (`const ErrorOr<T>&`, [basic.lookup.argdep]/3.2), a nested class/enum of
/// a known class template (`typename Outer<T>::Inner`), a top-level pack
/// expansion (`const Box<Ts>&...`, where every argument bound to the parameter
/// pack has the pattern's type and an empty pack binds no argument), or an
/// unexpanded C++26 pack index over a partially-substituted pack (`Ts...[I]`,
/// contributing only the intersection shared by every element) — the
/// guaranteed namespace(s) (with inline-namespace transparency and the class
/// template or nested member as bringer) and any guaranteed template-argument
/// entities are included. Bare template parameters (`T`, `Ts...`), dependent
/// member names on unknown types (`typename T::Inner`), and nested unexpanded
/// pack expansions inside template argument lists (`Outer<Box<Ts>...>`) or
/// function types (`int (*)(Box<Ts>...)`) contribute nothing.
///
/// What the finished unit cannot answer (spec/ast.md §29.2): an associated
/// class template specialization that was never instantiated has no
/// definition, so its bases, and what they associate, are missing (sema
/// instantiates it first; here it stays incomplete). `std::meta` is found
/// by the unit's lookup tables, which hold its inline namespaces' members
/// but do not follow using-directives.
pub fn associated_entities(ast: &Ast, t: QualType) -> AssocSet {
    let mut out = AssocSet::default();
    let meta = || std_meta(ast);
    Assoc { ast, meta: &meta, include_dependent: true }.add_type(t, &mut out, 0, true);
    out
}

/// Like [`associated_entities`], with per-namespace bringer tracking enabled
/// ([`AssocSet::with_bringers`], [`AssocSet::bringers_by_namespace`]).
pub fn associated_entities_with_bringers(ast: &Ast, t: QualType) -> AssocSet {
    let mut out = AssocSet::with_bringers();
    let meta = || std_meta(ast);
    Assoc { ast, meta: &meta, include_dependent: true }.add_type(t, &mut out, 0, true);
    out
}

/// Adds the associated entities of type `t` to `out`, at recursion depth
/// `depth` (0 for an argument's type; [`MAX_ASSOC_DEPTH`]). `meta`
/// resolves `std::meta` the first time a `std::meta::info` is met (it is
/// called again for each one). Includes contributions guaranteed across every
/// specialization from dependent class template specializations, nested
/// members of known class templates, top-level pack expansions (per bound
/// argument), and C++26 pack-index intersections ([basic.lookup.argdep]/3.2).
pub fn add_type_associated(
    ast: &Ast,
    t: QualType,
    out: &mut AssocSet,
    depth: u32,
    meta: &dyn Fn() -> Option<StdMeta>,
) {
    Assoc { ast, meta, include_dependent: true }.add_type(t, out, depth, true);
}

/// Like [`add_type_associated`], restricted to concrete non-dependent types
/// (used by sema's argument-dependent lookup to match clang's
/// `[basic.lookup.argdep]/3.8` handling of function templates in overload-set
/// arguments).
pub fn add_type_associated_concrete(
    ast: &Ast,
    t: QualType,
    out: &mut AssocSet,
    depth: u32,
    meta: &dyn Fn() -> Option<StdMeta>,
) {
    Assoc { ast, meta, include_dependent: false }.add_type(t, out, depth, false);
}

/// `std::meta` and `std::meta::operators` as the unit's lookup tables
/// find them (members of inline namespaces included; using-directives not
/// followed).
pub fn std_meta(ast: &Ast) -> Option<StdMeta> {
    let syms = ast.symbols();
    let ns_named = |ctx: DeclId, name: &str| {
        let s = syms.get(name)?;
        ast.lookup_local(ctx, DeclName::ident(s))
            .iter()
            .find(|&d| ast.decls.get(d).kind() == DeclKind::Namespace)
    };
    let std = ns_named(ast.tu, "std")?;
    let ns = ast.primary_context(ns_named(std, "meta")?);
    let operators = syms.get("operators").and_then(|s| {
        ast.lookup_local(ns, DeclName::ident(s))
            .iter()
            .find(|&d| ast.decls.get(d).kind() == DeclKind::Enum)
    });
    Some(StdMeta { ns, operators })
}

impl Ast {
    /// The innermost namespace (or the translation unit) enclosing `d`,
    /// as a primary context.
    pub fn innermost_namespace(&self, d: DeclId) -> Option<DeclId> {
        let mut cur = self.decls.get(d).ctx();
        while let Some(c) = cur {
            if matches!(self.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                return Some(self.primary_context(c));
            }
            cur = self.decls.get(c).ctx();
        }
        None
    }
}

struct Assoc<'a> {
    ast: &'a Ast,
    meta: &'a dyn Fn() -> Option<StdMeta>,
    include_dependent: bool,
}

#[derive(Clone, Copy)]
enum DepMemberKind {
    ClassOrEnum,
    ClassTemplate,
    /// A type template ([temp.arg.template]/1, [basic.lookup.argdep]/3.3):
    /// a class template or alias template.
    TypeTemplate,
}

#[derive(Clone, Copy)]
enum DepStep {
    Member(Symbol),
    MemberTemplate(Symbol),
}

struct DepNnsClass {
    def: DeclId,
    root_ct: Option<(DeclId, Vec<DepStep>)>,
}

impl Assoc<'_> {
    fn kind_of(&self, d: DeclId) -> DeclKind {
        self.ast.decls.get(d).kind()
    }

    fn add_namespace(&self, ns: DeclId, bringer: Option<DeclId>, out: &mut AssocSet) {
        if out.track_bringers {
            let idx = if let Some(i) = out.namespaces.iter().position(|&n| n == ns) {
                i
            } else {
                let i = out.namespaces.len();
                out.namespaces.push(ns);
                i
            };
            let b = bringer.unwrap_or(ns);
            let pair = (idx as u32, b);
            if out.ns_bringers.contains(&pair) {
                return;
            }
            out.ns_bringers.push(pair);
        } else {
            if out.namespaces.contains(&ns) {
                return;
            }
            out.namespaces.push(ns);
        }
        // /3 ([namespace.def]/7): an inline namespace adds its enclosing
        // namespace (walking past linkage/export wrappers), and a namespace
        // its inline namespaces.
        let ast = self.ast;
        if self.kind_of(ns) == DeclKind::Namespace
            && ast.decls.namespace(ast.first(ns)).is_some_and(crate::decl::NamespaceData::is_inline)
            && let Some(p) = ast.innermost_namespace(ns)
        {
            self.add_namespace(p, bringer, out);
        }
        for &c in ast.lookup.inline_children(ns) {
            self.add_namespace(c, bringer, out);
        }
    }

    fn add_entity_ns(&self, d: DeclId, bringer: DeclId, out: &mut AssocSet) {
        if let Some(ns) = self.ast.innermost_namespace(d) {
            self.add_namespace(ns, Some(bringer), out);
        }
    }

    /// Adds class `c` (and its innermost enclosing namespace, nothing
    /// else) as an associated class.
    fn add_class_only(&self, c: DeclId, out: &mut AssocSet) {
        let f = self.ast.first(c);
        if out.classes.contains(&f) {
            return;
        }
        out.classes.push(f);
        self.add_entity_ns(c, f, out);
    }

    /// /3.2: the class, the class it is a member of, its bases; a
    /// specialization's template arguments (its own only: not a base's or
    /// the enclosing class's, as clang `addAssociatedClassesAndNamespaces`).
    ///
    /// Presence in `out.classes` is tracked apart from `out.expanded`
    /// (enclosing class and template arguments) and `out.bases_expanded`
    /// (base-class walk), so a class first added only as an enclosing class
    /// or a base is still fully expanded when later reached as an
    /// associated class itself, and has its bases walked when later reached
    /// as a base (WP-3730).
    fn add_class(&self, c: DeclId, out: &mut AssocSet, depth: u32) {
        let ast = self.ast;
        let f = ast.first(c);
        self.add_class_only(c, out);
        if out.expanded.contains(&f) {
            return;
        }
        out.expanded.push(f);
        if let Some(p) = ast.decls.get(c).ctx()
            && is_class_kind(self.kind_of(p))
        {
            self.add_class_only(p, out);
        }
        if let Some((_, s)) = ast.spec_info(c) {
            self.add_args(s.args, out, depth + 1);
        }
        let mut stack = Vec::new();
        if !out.bases_expanded.contains(&f) {
            out.bases_expanded.push(f);
            stack.push(ast.definition(c).unwrap_or(c));
        }
        while let Some(x) = stack.pop() {
            for b in ast.decls.bases(x, &ast.lists) {
                if let Some(b) = ast.types.as_record(b.ty)
                    && !self.is_templated_entity(b)
                {
                    self.add_class_only(b, out);
                    let bf = ast.first(b);
                    if !out.bases_expanded.contains(&bf) {
                        out.bases_expanded.push(bf);
                        stack.push(ast.definition(b).unwrap_or(b));
                    }
                }
            }
        }
    }

    fn add_template_arg(&self, n: TemplateNameId, out: &mut AssocSet, depth: u32) {
        if depth > MAX_ASSOC_DEPTH {
            return;
        }
        let ast = self.ast;
        // [basic.lookup.argdep]/3.3 (C++23 /3.2; P2841R7) and
        // [temp.arg.template]/1: "the templates used as type
        // template template arguments; and the classes of which
        // any member templates used as type template template
        // arguments are members." Both class templates and alias
        // templates are type templates; constant, variable
        // template, and concept template arguments do not
        // contribute ([basic.lookup.argdep]/3.3 Note 3).
        // Known Clang divergence: clang 19 and 22 restrict
        // template template argument ADL to class templates only
        // (ignoring alias templates).
        let cn = ast.types.canonical_template_name(n);
        match ast.types.template_name_view(cn) {
            TemplateName::Template(d)
                if matches!(
                    self.kind_of(d),
                    DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate
                ) =>
            {
                if let Some(p) = ast.decls.get(d).ctx()
                    && is_class_kind(self.kind_of(p))
                    && !self.is_templated_entity(p)
                {
                    self.add_class_only(p, out);
                }
                self.add_entity_ns(d, ast.first(d), out);
            }
            TemplateName::DependentIdentifier { nns, name } if self.include_dependent => {
                if let Some(member_tt) = self.resolve_guaranteed_member_template(
                    nns,
                    name,
                    DepMemberKind::TypeTemplate,
                    depth + 1,
                ) {
                    self.add_entity_ns(member_tt, ast.first(member_tt), out);
                }
            }
            TemplateName::SubstTemplateTemplateParmPack { args, .. } if self.include_dependent => {
                self.add_args(args, out, depth + 1);
            }
            _ => {}
        }
    }

    fn add_args(&self, l: ArgListId, out: &mut AssocSet, depth: u32) {
        if depth > MAX_ASSOC_DEPTH {
            return;
        }
        let ast = self.ast;
        for a in ast.types.args(l) {
            match a.view() {
                ArgView::Type(t) => self.add_type(t, out, depth + 1, false),
                ArgView::Template(n) => self.add_template_arg(n, out, depth),
                ArgView::Pack(p) => self.add_args(p, out, depth + 1),
                _ => {}
            }
        }
    }

    /// True when closure type `c` is a templated pattern closure: either it
    /// was created in a dependent context (`DeclFlags::DEPENDENT_CTX`, covering
    /// variable-template initializers, variable-template partial
    /// specializations, function-template default arguments, template-parameter
    /// defaults, alias templates, requires-clauses, concepts, class-template
    /// NSDMIs/static members, and nested lambdas), or it is owned by a
    /// parameter declared before the first invented `auto` parameter of an
    /// abbreviated function template or generic lambda (`[dcl.fct]/22`), where
    /// `DEPENDENT_CTX` was added retroactively to the parameter only.
    fn is_templated_closure(&self, c: DeclId) -> bool {
        let ast = self.ast;
        let f = ast.first(c);
        if ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX)
            || (f != c && ast.decls.get(f).has(DeclFlags::DEPENDENT_CTX))
        {
            return true;
        }
        if let Some(owner) = ast.closure_owner(f)
            && self.kind_of(owner) == DeclKind::ParmVar
            && let Some(fn_decl) = ast.decls.get(owner).ctx()
            && let Some(ft) = ast.described_template(fn_decl)
            && ast.member_spec_info(ast.first(ft)).is_none()
            && ast.template_info(ft).is_some_and(|i| {
                ast.lists
                    .iter::<DeclId>(ast.templates.param_list(i.params).params)
                    .any(|tp| ast.decls.get(tp).has(DeclFlags::IMPLICIT))
            })
        {
            return true;
        }
        false
    }

    /// True when `d` is a template pattern, a partial specialization, or a
    /// declaration enclosed in one (member class/enum of a class template or
    /// partial specialization, local class/enum of a function template or of a
    /// friend function defined inside a templated class, closure type or local
    /// class/enum inside a lambda in a template context such as a
    /// variable-template initializer, function-template default argument,
    /// template-parameter default argument, or alias template).
    fn is_templated_entity(&self, mut d: DeclId) -> bool {
        let ast = self.ast;
        for _ in 0..MAX_ASSOC_DEPTH {
            let k = self.kind_of(d);
            if matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit) {
                return false;
            }
            let f = ast.first(d);
            if ast.described_template(d).is_some()
                || (f != d && ast.described_template(f).is_some())
                || matches!(
                    k,
                    DeclKind::ClassTemplatePartialSpecialization
                        | DeclKind::VarTemplatePartialSpecialization
                )
                || ast.partial_spec_info(d).is_some()
                || (f != d && ast.partial_spec_info(f).is_some())
                || crate::templates::is_template_kind(k)
            {
                return true;
            }
            // A closure type in a template initializer, default argument,
            // template-parameter default, alias template, or requires-clause
            // often has the enclosing namespace (rather than the template) as
            // its semantic `ctx`, so consult `is_templated_closure`. If an
            // outer lambda's parameter owns this closure (e.g., a nested
            // lambda in a parameter default argument before an invented `auto`
            // parameter), step into that enclosing call operator so the walk
            // reaches the outer closure.
            if ast.closure_lambda(d).is_some() {
                if self.is_templated_closure(d) {
                    return true;
                }
                if let Some(owner) = ast.closure_owner(f)
                    && self.kind_of(owner) == DeclKind::ParmVar
                    && let Some(fn_decl) = ast.decls.get(owner).ctx()
                    && ast.call_op_lambda(fn_decl).is_some()
                    && ast.decls.get(fn_decl).ctx().map(|c| ast.first(c)) != Some(f)
                {
                    d = fn_decl;
                    continue;
                }
            }
            // A non-template friend function defined inside a class has the
            // enclosing namespace as its semantic `ctx` while its lexical
            // context is the befriending class ([namespace.memdef]/3,
            // [temp.friend]/1). Walk its lexical context so local classes and
            // enumerations inside a templated class's friend definition reach
            // the enclosing templated class, while concrete instantiated friend
            // definitions and friends of non-template classes walk through the
            // concrete class to the namespace and stay concrete.
            let next = if k == DeclKind::Function
                && ast.decls.get(d).misc().friend() != FriendKind::None
            {
                ast.decls.lexical_ctx(d)
            } else {
                ast.decls.get(d).ctx()
            };
            let Some(p) = next else { break };
            d = p;
        }
        false
    }

    /// The primary template declaration (first decl) if `d` is a template
    /// pattern or partial specialization.
    fn templated_owner_template(&self, d: DeclId) -> Option<DeclId> {
        let ast = self.ast;
        let f = ast.first(d);
        ast.described_template(d)
            .or_else(|| (f != d).then(|| ast.described_template(f)).flatten())
            .or_else(|| {
                ast.partial_spec_info(d)
                    .or_else(|| (f != d).then(|| ast.partial_spec_info(f)).flatten())
                    .map(|(_, p)| p.template)
            })
            .map(|t| ast.first(t))
    }

    /// Walks outward from class/pattern `c` to the outermost enclosing class
    /// template (if any) and returns `(first_root_ct, path_from_root)`.
    fn templated_root_of(&self, mut c: DeclId) -> Option<(DeclId, Vec<DepStep>)> {
        let ast = self.ast;
        let mut root: Option<DeclId> = None;
        let mut rev = Vec::new();
        for _ in 0..MAX_ASSOC_DEPTH {
            if let Some(first_ct) = self.templated_owner_template(c) {
                if let Some(p) = ast.decls.get(first_ct).ctx()
                    && is_class_kind(self.kind_of(p))
                    && self.is_templated_entity(p)
                {
                    let sym = ast.decls.get(first_ct).name().as_ident()?;
                    rev.push(DepStep::MemberTemplate(sym));
                    c = p;
                    continue;
                }
                root = Some(first_ct);
                break;
            }
            let Some(p) = ast.decls.get(c).ctx() else { break };
            if is_class_kind(self.kind_of(p)) {
                let sym = ast.decls.get(c).name().as_ident()?;
                rev.push(DepStep::Member(sym));
                c = p;
            } else {
                break;
            }
        }
        root.map(|ct| {
            rev.reverse();
            (ct, rev)
        })
    }

    fn matches_dep_member_kind(&self, d: DeclId, expected: DepMemberKind) -> bool {
        let k = self.kind_of(d);
        match expected {
            DepMemberKind::ClassOrEnum => is_class_kind(k) || k == DeclKind::Enum,
            DepMemberKind::ClassTemplate => k == DeclKind::ClassTemplate,
            DepMemberKind::TypeTemplate => {
                matches!(k, DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate)
            }
        }
    }

    /// True when any visible partial specialization, explicit specialization,
    /// explicit member-class specialization, or member class template
    /// specialization reachable from class template `ct` along `path` conflicts
    /// with `expected` at the leaf (or is an undefined specialization that
    /// could redefine it elsewhere).
    fn check_template_conflicts(
        &self,
        ct: DeclId,
        path: &[DepStep],
        expected: DepMemberKind,
        is_specialized: bool,
        depth: u32,
    ) -> bool {
        if path.is_empty() || depth > MAX_ASSOC_DEPTH {
            return false;
        }
        let ast = self.ast;
        let first_ct = ast.first(ct);
        let explicit_member_ct = is_specialized
            || ast
                .member_spec_info(first_ct)
                .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization);

        if let Some(pat) = ast.template_info(first_ct).and_then(|i| i.pattern) {
            if let Some(pat_def) = ast.definition(pat) {
                if self.check_scope_conflicts(
                    pat_def,
                    path,
                    expected,
                    explicit_member_ct,
                    depth + 1,
                ) {
                    return true;
                }
            } else if explicit_member_ct {
                return true;
            }
        } else if explicit_member_ct {
            return true;
        }

        for &pi in ast.templates.partials_of(first_ct) {
            if let Some(p) = ast.templates.partial(pi) {
                let Some(def) = ast.definition(p.partial) else {
                    return true;
                };
                if self.check_scope_conflicts(def, path, expected, true, depth + 1) {
                    return true;
                }
            }
        }

        for &spec in ast.templates.specs_of(first_ct) {
            let explicit = ast
                .spec_info(spec)
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization);
            if let Some(def) = ast.definition(spec) {
                if self.check_scope_conflicts(def, path, expected, explicit, depth + 1) {
                    return true;
                }
            } else if explicit {
                return true;
            }
        }
        false
    }

    /// Walks one segment of `path` inside record definition `cur_def`.
    fn check_scope_conflicts(
        &self,
        cur_def: DeclId,
        path: &[DepStep],
        expected: DepMemberKind,
        is_specialized: bool,
        depth: u32,
    ) -> bool {
        if depth > MAX_ASSOC_DEPTH {
            return true;
        }
        let Some((&step, rest)) = path.split_first() else {
            return false;
        };
        let ast = self.ast;
        let name = match step {
            DepStep::Member(s) | DepStep::MemberTemplate(s) => s,
        };
        let found = ast.lookup_local(cur_def, DeclName::ident(name));
        if found.is_empty() {
            return is_specialized && ast.decls.bases(cur_def, &ast.lists).next().is_some();
        }
        if rest.is_empty() {
            return !found.iter().any(|d| self.matches_dep_member_kind(d, expected));
        }
        match step {
            DepStep::Member(_) => {
                let Some(member) = found.iter().find(|&d| is_class_kind(self.kind_of(d))) else {
                    return true;
                };
                let explicit_member = ast
                    .member_spec_info(ast.first(member))
                    .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization);
                let specialized_next = is_specialized || explicit_member;
                if let Some(m_def) = ast.definition(member) {
                    self.check_scope_conflicts(m_def, rest, expected, specialized_next, depth + 1)
                } else {
                    specialized_next
                }
            }
            DepStep::MemberTemplate(_) => {
                let Some(member_ct) =
                    found.iter().find(|&d| self.kind_of(d) == DeclKind::ClassTemplate)
                else {
                    return true;
                };
                self.check_template_conflicts(member_ct, rest, expected, is_specialized, depth + 1)
            }
        }
    }

    fn resolve_dependent_member_class(
        &self,
        inner_nns: NnsId,
        inner_name: Symbol,
        depth: u32,
    ) -> Option<DepNnsClass> {
        let ast = self.ast;
        let mut parent = self.resolve_dependent_nns_class(inner_nns, depth)?;
        if let Some((_, path)) = &mut parent.root_ct {
            path.push(DepStep::Member(inner_name));
        }
        let mid = ast
            .lookup_local(parent.def, DeclName::ident(inner_name))
            .iter()
            .find(|&d| is_class_kind(self.kind_of(d)))?;
        let mid_def = ast.definition(mid)?;
        Some(DepNnsClass { def: mid_def, root_ct: parent.root_ct })
    }

    /// Resolves a dependent nested-name-specifier `nns` rooted at a known class
    /// template specialization (`Outer<T>::`, `Outer<T>::Mid::`,
    /// `Outer<T>::template Nested<U>::`). Returns `None` for bare template
    /// parameters (`T::`), unknown bases, or alias templates.
    fn resolve_dependent_nns_class(&self, nns: NnsId, depth: u32) -> Option<DepNnsClass> {
        if depth > MAX_ASSOC_DEPTH {
            return None;
        }
        let ast = self.ast;
        match ast.types.nns_view(nns) {
            Nns::Identifier { prefix: Some(inner_nns), name: inner_name } => {
                self.resolve_dependent_member_class(inner_nns, inner_name, depth + 1)
            }
            Nns::Type { ty, .. } => match ast.types.canonical_view(ty) {
                TypeView::TemplateSpecialization { name, alias: false, .. } => {
                    let ct = ast.types.template_decl(name)?;
                    if self.kind_of(ct) != DeclKind::ClassTemplate {
                        return None;
                    }
                    let pat = ast.template_info(ct).and_then(|i| i.pattern)?;
                    let pat_def = ast.definition(pat)?;
                    let root_ct = self
                        .templated_root_of(pat_def)
                        .or_else(|| Some((ast.first(ct), Vec::new())));
                    Some(DepNnsClass { def: pat_def, root_ct })
                }
                TypeView::DependentName { nns: inner_nns, name: inner_name, .. } => {
                    self.resolve_dependent_member_class(inner_nns, inner_name, depth + 1)
                }
                TypeView::DependentTemplateSpecialization {
                    nns: inner_nns,
                    name: inner_name,
                    ..
                } => {
                    let mut parent = self.resolve_dependent_nns_class(inner_nns, depth + 1)?;
                    if let Some((_, path)) = &mut parent.root_ct {
                        path.push(DepStep::MemberTemplate(inner_name));
                    }
                    let inner_ct = ast
                        .lookup_local(parent.def, DeclName::ident(inner_name))
                        .iter()
                        .find(|&d| self.kind_of(d) == DeclKind::ClassTemplate)?;
                    let pat = ast.template_info(inner_ct).and_then(|i| i.pattern)?;
                    let pat_def = ast.definition(pat)?;
                    let root_ct =
                        parent.root_ct.or_else(|| Some((ast.first(inner_ct), Vec::new())));
                    Some(DepNnsClass { def: pat_def, root_ct })
                }
                TypeView::Record(r) => {
                    let def = ast.definition(r)?;
                    let root_ct = self.templated_root_of(def);
                    Some(DepNnsClass { def, root_ct })
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// [basic.lookup.argdep]/3.2 for a dependent specialization of class
    /// template `ct`: every specialization shares `ct`'s innermost enclosing
    /// namespace (with `ct` as bringer) and, if `ct` is a member of a concrete
    /// non-templated enclosing class, that enclosing class.
    fn add_class_template(&self, ct: DeclId, args: ArgListId, out: &mut AssocSet, depth: u32) {
        let ast = self.ast;
        if let Some(p) = ast.decls.get(ct).ctx()
            && is_class_kind(self.kind_of(p))
            && !self.is_templated_entity(p)
        {
            self.add_class_only(p, out);
        }
        self.add_entity_ns(ct, ast.first(ct), out);
        self.add_args(args, out, depth + 1);
    }

    /// Guaranteed associated entities ([basic.lookup.argdep]/3.2) for a
    /// templated record `d` (a class template pattern, a partial
    /// specialization, a member class inside one, or a local class inside a
    /// template): never adds `d`, any templated enclosing class, or any bases
    /// to `out.classes`, because each specialization has its own distinct
    /// class and explicit specializations can replace bases and friends.
    /// Contributes only the guaranteed innermost enclosing namespace (with
    /// inline-namespace transparency and bringer(s)), plus the direct
    /// concrete non-templated enclosing class when `d` itself is a member
    /// class template pattern/partial specialization of one.
    fn add_templated_record(&self, d: DeclId, out: &mut AssocSet, depth: u32) {
        let ast = self.ast;
        let f = ast.first(d);
        if let Some((_, ps)) = ast
            .partial_spec_info(d)
            .or_else(|| (f != d).then(|| ast.partial_spec_info(f)).flatten())
        {
            self.add_class_template(ps.template, ps.args, out, depth);
            return;
        }
        if let Some((_, s)) =
            ast.spec_info(d).or_else(|| (f != d).then(|| ast.spec_info(f)).flatten())
        {
            self.add_class_template(s.template, s.args, out, depth);
            return;
        }
        if let Some(ct) = ast
            .described_template(d)
            .or_else(|| (f != d).then(|| ast.described_template(f)).flatten())
        {
            let ct = ast.first(ct);
            if let Some(p) = ast.decls.get(ct).ctx()
                && is_class_kind(self.kind_of(p))
                && !self.is_templated_entity(p)
            {
                self.add_class_only(p, out);
            }
            self.add_entity_ns(ct, ct, out);
            return;
        }
        self.add_entity_ns(d, f, out);
        if let Some(p) = ast.decls.get(d).ctx()
            && is_class_kind(self.kind_of(p))
        {
            let enclosing_bringer =
                self.templated_owner_template(p).unwrap_or_else(|| ast.first(p));
            self.add_entity_ns(p, enclosing_bringer, out);
        }
    }

    /// Guaranteed associated entities ([basic.lookup.argdep]/3.3) for a
    /// templated enumeration `d` (a member enum of a class template/partial
    /// specialization or a local enum of a template): never adds `d` to
    /// `out.enums` or any templated enclosing class to `out.classes`.
    /// Contributes only the guaranteed innermost enclosing namespace (with
    /// inline-namespace transparency and bringer(s)).
    fn add_templated_enum(&self, d: DeclId, out: &mut AssocSet) {
        let ast = self.ast;
        self.add_entity_ns(d, ast.first(d), out);
        if let Some(p) = ast.decls.get(d).ctx()
            && is_class_kind(self.kind_of(p))
        {
            let enclosing_bringer =
                self.templated_owner_template(p).unwrap_or_else(|| ast.first(p));
            self.add_entity_ns(p, enclosing_bringer, out);
        }
    }

    /// [basic.lookup.argdep]/3.2–/3.3 for a dependent member type
    /// `typename Outer<T>::Inner` (or `Outer<T>::Mid::Inner`): contributes its
    /// namespace only when `Outer` is a known class template whose pattern
    /// declares `Inner` as a nested class or enum (not a typedef/alias) and no
    /// visible specialization redefines any path segment otherwise. Does not
    /// expand `Outer`'s template arguments.
    fn add_dependent_name(&self, nns: NnsId, name: Symbol, out: &mut AssocSet, depth: u32) {
        let ast = self.ast;
        let Some(mut owner) = self.resolve_dependent_nns_class(nns, depth) else {
            return;
        };
        if let Some((ct, path)) = &mut owner.root_ct {
            path.push(DepStep::Member(name));
            if self.check_template_conflicts(*ct, path, DepMemberKind::ClassOrEnum, false, 0) {
                return;
            }
        }
        if let Some(member) = ast
            .lookup_local(owner.def, DeclName::ident(name))
            .iter()
            .find(|&d| self.matches_dep_member_kind(d, DepMemberKind::ClassOrEnum))
        {
            self.add_entity_ns(member, ast.first(member), out);
            let enclosing_bringer =
                self.templated_owner_template(owner.def).unwrap_or_else(|| ast.first(owner.def));
            self.add_entity_ns(owner.def, enclosing_bringer, out);
        }
    }

    /// Resolves `nns::template name` to its guaranteed member template of
    /// `expected` kind when `nns` is rooted at a known class template and no
    /// visible specialization conflicts along the path.
    fn resolve_guaranteed_member_template(
        &self,
        nns: NnsId,
        name: Symbol,
        expected: DepMemberKind,
        depth: u32,
    ) -> Option<DeclId> {
        let ast = self.ast;
        let mut owner = self.resolve_dependent_nns_class(nns, depth)?;
        if let Some((ct, path)) = &mut owner.root_ct {
            path.push(DepStep::MemberTemplate(name));
            if self.check_template_conflicts(*ct, path, expected, false, 0) {
                return None;
            }
        }
        ast.lookup_local(owner.def, DeclName::ident(name))
            .iter()
            .find(|&d| self.matches_dep_member_kind(d, expected))
    }

    /// [basic.lookup.argdep]/3.3 (C++23 /3.2) for
    /// `typename Outer<T>::template Nested<U>` when `Nested` is a member class
    /// template of known class template `Outer`. Contributes `Nested`'s
    /// namespace and `Nested`'s own template arguments (not `Outer`'s).
    fn add_dependent_template_spec(
        &self,
        nns: NnsId,
        name: Symbol,
        args: ArgListId,
        out: &mut AssocSet,
        depth: u32,
    ) {
        if let Some(member_ct) =
            self.resolve_guaranteed_member_template(nns, name, DepMemberKind::ClassTemplate, depth)
        {
            self.add_entity_ns(member_ct, self.ast.first(member_ct), out);
            self.add_args(args, out, depth + 1);
        }
    }

    /// [basic.lookup.argdep]/3.2 for a dependent specialization whose template
    /// name is a partially-substituted template template parameter pack
    /// (`TTs<Us>...` after `TTs` was bound to concrete templates): each class
    /// template element contributes like [`Self::add_class_template`].
    fn add_subst_template_pack_spec(
        &self,
        tt_pack: ArgListId,
        args: ArgListId,
        out: &mut AssocSet,
        depth: u32,
    ) {
        if depth > MAX_ASSOC_DEPTH {
            return;
        }
        let ast = self.ast;
        for a in ast.types.args(tt_pack) {
            match a.view() {
                ArgView::Template(tn) => {
                    if let Some(d) = ast.types.template_decl(tn)
                        && self.kind_of(d) == DeclKind::ClassTemplate
                    {
                        self.add_class_template(d, args, out, depth);
                    }
                }
                ArgView::Pack(inner) => {
                    self.add_subst_template_pack_spec(inner, args, out, depth + 1);
                }
                _ => {}
            }
        }
    }

    /// Flattens a substituted type parameter pack's argument list into its
    /// element types, returning `false` if any entry is non-type or exceeds
    /// [`MAX_ASSOC_DEPTH`].
    fn collect_pack_type_elements(
        &self,
        l: ArgListId,
        out: &mut Vec<QualType>,
        depth: u32,
    ) -> bool {
        if depth > MAX_ASSOC_DEPTH {
            return false;
        }
        for a in self.ast.types.args(l) {
            match a.view() {
                ArgView::Type(t) => out.push(t),
                ArgView::Pack(inner) => {
                    if !self.collect_pack_type_elements(inner, out, depth + 1) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    /// [basic.lookup.argdep]/3 for an unexpanded C++26 pack index
    /// (`Ts...[I]`): only the entities guaranteed across EVERY element of a
    /// partially-substituted pack (the intersection across elements) are
    /// guaranteed across every specialization. An unexpanded or empty pack
    /// contributes nothing.
    fn add_pack_indexing(&self, pattern: QualType, out: &mut AssocSet, depth: u32) {
        if depth > MAX_ASSOC_DEPTH {
            return;
        }
        let TypeView::SubstTemplateTypeParmPack { pack, .. } =
            self.ast.types.canonical_view(pattern)
        else {
            return;
        };
        let mut elems = Vec::new();
        if !self.collect_pack_type_elements(pack, &mut elems, depth + 1) || elems.is_empty() {
            return;
        }

        let eval_elem = |ty: QualType| {
            let mut s =
                if out.track_bringers { AssocSet::with_bringers() } else { AssocSet::default() };
            self.add_type(ty, &mut s, depth + 1, false);
            s
        };

        let mut common = eval_elem(elems[0]);
        let mut ns_bringers =
            if out.track_bringers { common.bringers_by_namespace() } else { Vec::new() };

        for &ty in &elems[1..] {
            if common.namespaces.is_empty() && common.classes.is_empty() && common.enums.is_empty()
            {
                return;
            }
            let next = eval_elem(ty);
            if out.track_bringers {
                let next_bringers = next.bringers_by_namespace();
                let mut kept_ns = Vec::with_capacity(common.namespaces.len());
                let mut kept_br = Vec::with_capacity(ns_bringers.len());
                for (n, mut br) in common.namespaces.into_iter().zip(ns_bringers) {
                    if let Some(pos) = next.namespaces.iter().position(|&x| x == n) {
                        let nb = &next_bringers[pos];
                        br.retain(|b| nb.contains(b));
                        kept_ns.push(n);
                        kept_br.push(br);
                    }
                }
                common.namespaces = kept_ns;
                ns_bringers = kept_br;
            } else {
                common.namespaces.retain(|n| next.namespaces.contains(n));
            }
            common.classes.retain(|c| next.classes.contains(c));
            common.enums.retain(|e| next.enums.contains(e));
            common.expanded.retain(|c| next.expanded.contains(c));
            common.bases_expanded.retain(|c| next.bases_expanded.contains(c));
        }

        Self::merge_assoc_intersection(out, common, ns_bringers);
    }

    fn merge_assoc_intersection(
        out: &mut AssocSet,
        common: AssocSet,
        ns_bringers: Vec<Vec<DeclId>>,
    ) {
        for c in common.classes {
            if !out.classes.contains(&c) {
                out.classes.push(c);
            }
        }
        for c in common.expanded {
            if !out.expanded.contains(&c) {
                out.expanded.push(c);
            }
        }
        for c in common.bases_expanded {
            if !out.bases_expanded.contains(&c) {
                out.bases_expanded.push(c);
            }
        }
        for e in common.enums {
            if !out.enums.contains(&e) {
                out.enums.push(e);
            }
        }
        if out.track_bringers {
            for (n, br) in common.namespaces.into_iter().zip(ns_bringers) {
                let idx = if let Some(i) = out.namespaces.iter().position(|&x| x == n) {
                    i
                } else {
                    let i = out.namespaces.len();
                    out.namespaces.push(n);
                    i
                };
                if br.is_empty() {
                    let pair = (idx as u32, n);
                    if !out.ns_bringers.contains(&pair) {
                        out.ns_bringers.push(pair);
                    }
                } else {
                    for b in br {
                        let pair = (idx as u32, b);
                        if !out.ns_bringers.contains(&pair) {
                            out.ns_bringers.push(pair);
                        }
                    }
                }
            }
        } else {
            for n in common.namespaces {
                if !out.namespaces.contains(&n) {
                    out.namespaces.push(n);
                }
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per type form of [basic.lookup.argdep]/3")]
    fn add_type(&self, t: QualType, out: &mut AssocSet, depth: u32, allow_pack_expansion: bool) {
        if depth > MAX_ASSOC_DEPTH {
            return;
        }
        let ast = self.ast;
        match ast.types.canonical_view(t) {
            TypeView::Pointer(p)
            | TypeView::LValueRef(p)
            | TypeView::RValueRef(p)
            | TypeView::IncompleteArray(p)
            | TypeView::Atomic(p)
            | TypeView::ExtQual { base: p, .. }
            | TypeView::DependentAddrSpace { pointee: p, .. } => {
                self.add_type(p, out, depth + 1, false);
            }
            TypeView::PackExpansion { pattern, .. }
                if self.include_dependent && allow_pack_expansion =>
            {
                self.add_type(pattern, out, depth + 1, false);
            }
            TypeView::PackIndexing { pattern, selected, .. } if self.include_dependent => {
                if let Some(s) = selected {
                    self.add_type(s, out, depth + 1, false);
                } else {
                    self.add_pack_indexing(pattern, out, depth);
                }
            }
            TypeView::SubstTemplateTypeParmPack { pack, .. } if self.include_dependent => {
                self.add_args(pack, out, depth + 1);
            }
            TypeView::TypeOf { operand: TypeOfOperand::Type(inner), .. }
                if self.include_dependent =>
            {
                self.add_type(inner, out, depth + 1, false);
            }
            TypeView::ConstantArray(a) => self.add_type(a.elem, out, depth + 1, false),
            TypeView::VariableArray { elem, .. } => self.add_type(elem, out, depth + 1, false),
            TypeView::DependentSizedArray { elem, .. } if self.include_dependent => {
                self.add_type(elem, out, depth + 1, false);
            }
            TypeView::Function(f) => {
                for &p in ast.types.params(&f) {
                    self.add_type(p, out, depth + 1, false);
                }
                self.add_type(f.ret(), out, depth + 1, false);
            }
            TypeView::MemberPointer { pointee, class } => {
                self.add_type(QualType::from(class), out, depth + 1, false);
                self.add_type(pointee, out, depth + 1, false);
            }
            TypeView::Record(d) => {
                if self.is_templated_entity(d) {
                    if self.include_dependent {
                        self.add_templated_record(d, out, depth);
                    }
                } else {
                    self.add_class(d, out, depth);
                }
            }
            TypeView::Enum(d) => {
                if self.is_templated_entity(d) {
                    if self.include_dependent {
                        self.add_templated_enum(d, out);
                    }
                } else {
                    // /3.3: the innermost enclosing namespace; the class of
                    // which it is a member.
                    if let Some(p) = ast.decls.get(d).ctx()
                        && is_class_kind(self.kind_of(p))
                    {
                        self.add_class_only(p, out);
                    }
                    let f = ast.first(d);
                    if !out.enums.contains(&f) {
                        out.enums.push(f);
                    }
                    self.add_entity_ns(d, f, out);
                }
            }
            TypeView::TemplateSpecialization { name, args, alias: false, .. }
                if self.include_dependent =>
            {
                let cn = ast.types.canonical_template_name(name);
                match ast.types.template_name_view(cn) {
                    TemplateName::Template(d) if self.kind_of(d) == DeclKind::ClassTemplate => {
                        self.add_class_template(d, args, out, depth);
                    }
                    TemplateName::SubstTemplateTemplateParmPack { args: tt_pack, .. } => {
                        self.add_subst_template_pack_spec(tt_pack, args, out, depth + 1);
                    }
                    _ => {}
                }
            }
            TypeView::DependentName { nns, name, .. } if self.include_dependent => {
                self.add_dependent_name(nns, name, out, depth);
            }
            TypeView::DependentTemplateSpecialization { nns, name, args, .. }
                if self.include_dependent =>
            {
                self.add_dependent_template_spec(nns, name, args, out, depth);
            }
            // /3.1 (P2996R13): the associated set of std::meta::info is the
            // enumeration std::meta::operators, so std::meta is its
            // associated namespace and an unqualified `type_of(r)` finds
            // std::meta::type_of.
            TypeView::Builtin(_)
                if ast.types.canonical(t).without_quals() == BuiltinType::MetaInfo.qual_type() =>
            {
                if let Some(m) = (self.meta)() {
                    let bringer = m.operators.map(|e| ast.first(e));
                    if let Some(f) = bringer
                        && !out.enums.contains(&f)
                    {
                        out.enums.push(f);
                    }
                    self.add_namespace(m.ns, bringer, out);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::builder::{AstBuilder, DeclHead};
    use crate::decl::TagKind;
    use crate::ids::ExprId;
    use crate::types::{ExcSpec, FuncInfo, Quals, TargetTypes, TemplateArg, TypeContext};
    use kiln_source::Loc;
    use kiln_source::symbol::Interner;

    #[test]
    fn pack_expansion_unwraps_top_level_and_excludes_nested_and_concrete() {
        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        let tu = ast.tu;
        let name = |s: &str| DeclName::ident(interner.intern(s));

        let ns = AstBuilder::new(&mut ast).namespace(
            DeclHead::new(tu, name("json"), Loc::INVALID),
            false,
            None,
        );
        let rec = AstBuilder::new(&mut ast).record(
            DeclHead::new(ns, name("Tag"), Loc::INVALID),
            TagKind::Struct,
            None,
        );
        let peer = AstBuilder::new(&mut ast).record(
            DeclHead::new(ns, name("Peer"), Loc::INVALID),
            TagKind::Struct,
            None,
        );
        let ns_b = AstBuilder::new(&mut ast).namespace(
            DeclHead::new(tu, name("other"), Loc::INVALID),
            false,
            None,
        );
        let rec_b = AstBuilder::new(&mut ast).record(
            DeclHead::new(ns_b, name("Other"), Loc::INVALID),
            TagKind::Struct,
            None,
        );
        let rec_ty: QualType = ast.types.record_type(rec).into();
        let peer_ty: QualType = ast.types.record_type(peer).into();
        let rec_b_ty: QualType = ast.types.record_type(rec_b).into();
        let const_rec = ast.types.qualify(rec_ty, Quals::CONST);
        let lref_rec = ast.types.lvalue_ref_to(const_rec);
        let pack_rec = ast.types.pack_expansion(lref_rec, None);

        // Top-level `PackExpansion` (function parameter pack) unwraps in dependent mode.
        let s_dep = associated_entities_with_bringers(&ast, pack_rec);
        assert_eq!(s_dep.namespaces, vec![ns]);
        assert_eq!(s_dep.classes, vec![rec]);
        assert_eq!(s_dep.bringers_by_namespace(), vec![vec![rec]]);

        // Concrete mode skips `PackExpansion` completely.
        let mut s_conc = AssocSet::with_bringers();
        add_type_associated_concrete(&ast, pack_rec, &mut s_conc, 0, &|| None);
        assert!(s_conc.namespaces.is_empty());
        assert!(s_conc.classes.is_empty());

        // Nested `PackExpansion` inside a function type (`void(const Tag&...)`) contributes nothing.
        let fn_pack = ast.types.function(
            BuiltinType::Void.qual_type(),
            &[pack_rec],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let s_fn_pack = associated_entities_with_bringers(&ast, fn_pack);
        assert!(s_fn_pack.namespaces.is_empty() && s_fn_pack.classes.is_empty());

        // `PackIndexing` computes the intersection across substituted pack elements.
        let dummy_idx = ExprId::new(1);
        let disjoint_args =
            ast.types.arg_list(&[TemplateArg::ty(rec_ty), TemplateArg::ty(rec_b_ty)]);
        let disjoint_pack = ast.types.subst_template_type_parm_pack(tu, 0, disjoint_args);
        let idx_disjoint = ast.types.pack_indexing(disjoint_pack, dummy_idx, None, None);
        let s_disjoint = associated_entities_with_bringers(&ast, idx_disjoint);
        assert!(s_disjoint.namespaces.is_empty() && s_disjoint.classes.is_empty());

        let same_ns_args = ast.types.arg_list(&[TemplateArg::ty(rec_ty), TemplateArg::ty(peer_ty)]);
        let same_ns_pack = ast.types.subst_template_type_parm_pack(tu, 0, same_ns_args);
        let idx_same_ns = ast.types.pack_indexing(same_ns_pack, dummy_idx, None, None);
        let s_same_ns = associated_entities_with_bringers(&ast, idx_same_ns);
        assert_eq!(s_same_ns.namespaces, vec![ns]);
        assert!(s_same_ns.classes.is_empty());
        assert_eq!(s_same_ns.bringers_by_namespace(), vec![vec![ns]]);

        let same_cls_args = ast.types.arg_list(&[TemplateArg::ty(rec_ty), TemplateArg::ty(rec_ty)]);
        let same_cls_pack = ast.types.subst_template_type_parm_pack(tu, 0, same_cls_args);
        let idx_same_cls = ast.types.pack_indexing(same_cls_pack, dummy_idx, None, None);
        let s_same_cls = associated_entities_with_bringers(&ast, idx_same_cls);
        assert_eq!(s_same_cls.namespaces, vec![ns]);
        assert_eq!(s_same_cls.classes, vec![rec]);
        assert_eq!(s_same_cls.bringers_by_namespace(), vec![vec![rec]]);

        // Concrete mode skips `PackIndexing` and `SubstTemplateTypeParmPack`.
        let mut s_idx_conc = AssocSet::with_bringers();
        add_type_associated_concrete(&ast, idx_same_cls, &mut s_idx_conc, 0, &|| None);
        assert!(s_idx_conc.namespaces.is_empty() && s_idx_conc.classes.is_empty());
        let mut s_subst_conc = AssocSet::with_bringers();
        add_type_associated_concrete(&ast, same_cls_pack, &mut s_subst_conc, 0, &|| None);
        assert!(s_subst_conc.namespaces.is_empty());

        // Depth bound (`MAX_ASSOC_DEPTH`) stops recursion cleanly inside a top-level `PackExpansion`.
        let mut deep = rec_ty;
        for _ in 0..MAX_ASSOC_DEPTH {
            deep = ast.types.pointer_to(deep);
        }
        deep = ast.types.pack_expansion(deep, None);
        let bounded = associated_entities(&ast, deep);
        assert!(bounded.namespaces.is_empty() && bounded.classes.is_empty());
    }
}
