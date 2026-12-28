//! The associated namespaces, classes and enumerations of a type
//! ([basic.lookup.argdep]/3), on the finished unit (spec/ast.md §29.2;
//! WP-3851). Sema's argument-dependent lookup calls the same functions
//! after instantiating the associated class template specializations it
//! needs; tooling clients call [`associated_entities`] on the `Ast` alone.

use crate::Ast;
use crate::decl::{DeclFlags, DeclKind, FriendKind};
use crate::expr::ExprKind;
use crate::ids::{ArgListId, DeclId, NnsId, QualType, TemplateNameId};
use crate::names::DeclName;
use crate::templates::SpecKind;
use crate::types::{
    ArgView, BuiltinType, Nns, TemplateArg, TemplateName, TypeFlags, TypeOfOperand, TypeView,
};
use kiln_source::symbol::Symbol;

/// Why an [`AssocSet`] is incomplete (spec/ast.md §29.2; WP-5009): the walker
/// stopped early or lacked a definition or lookup needed to compute the full
/// set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum AssocIncompleteReason {
    /// Type, template-argument, pack, nested-name-specifier, conflict-check, or
    /// enclosing-context recursion exceeded [`MAX_ASSOC_DEPTH`].
    DepthLimit = 1 << 0,
    /// A `std::meta::info` type was reached ([basic.lookup.argdep]/3.1),
    /// but `std::meta` was not found by the resolver (not declared in the
    /// unit, or only reachable via a using-directive not followed by
    /// [`std_meta`]).
    MissingStdMeta = 1 << 1,
    /// An associated non-explicit class template specialization (or member
    /// class of a specialization) had no definition in the AST because it was
    /// never instantiated, so its base classes and what they associate are
    /// missing.
    UninstantiatedSpecialization = 1 << 2,
    /// An undefined primary class template, member class pattern, partial
    /// specialization, or explicit specialization prevented dependent-member
    /// lookup or specialization-conflict checking. Plain never-defined
    /// non-template classes and forward-declared explicit specializations
    /// queried directly as associated classes are exact and do not set this
    /// reason.
    IncompleteClass = 1 << 3,
    /// An invalid or error-recovery type (`TypeView::Invalid` or
    /// `BuiltinType::Error`) was reached while walking the type, its
    /// dependent qualifiers, or its concrete base specifiers.
    InvalidType = 1 << 4,
    /// A dependent member name or member template (`typename O<T>::I`,
    /// `typename O<T>::template M<...>`, a dependent type template template
    /// argument, or an intermediate dependent qualifier segment) on a known
    /// class template could not be proven directly from the primary pattern
    /// alone (not declared directly on the pattern as a nested class/enum or
    /// member template — e.g., inherited from a base, an injected-class-name,
    /// an alias/typedef/using-declaration, or absent — redeclared by a visible
    /// partial or explicit specialization, or using a dependent member
    /// template-id / dependent template-id whose written arguments omit
    /// default template arguments or involve packs).
    UnresolvedDependentMember = 1 << 5,
    /// A class template pattern, member class pattern, or enclosing class
    /// template pattern reached through a dependent type has one or more base
    /// specifiers (dependent or non-dependent), so its associated set across
    /// specializations may include base-class entities.
    DependentBases = 1 << 6,
    /// A class template, member class, member class template, or enclosing
    /// class template along a dependent type's path has a visible partial
    /// specialization, explicit specialization, or explicit member
    /// specialization in the unit.
    SpecializedTemplate = 1 << 7,
}

impl AssocIncompleteReason {
    /// All [`AssocIncompleteReason`] variants in bit order.
    pub const ALL: [Self; 8] = [
        Self::DepthLimit,
        Self::MissingStdMeta,
        Self::UninstantiatedSpecialization,
        Self::IncompleteClass,
        Self::InvalidType,
        Self::UnresolvedDependentMember,
        Self::DependentBases,
        Self::SpecializedTemplate,
    ];
}

/// Bitset of [`AssocIncompleteReason`]s recorded on an [`AssocSet`]
/// (spec/ast.md §29.2; WP-5009). Empty ([`Self::NONE`]) means the walk
/// completed without hitting any early-stop or missing-definition limit.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct AssocIncompleteReasons(u8);

impl AssocIncompleteReasons {
    /// No incomplete reasons: the walk completed without truncation.
    pub const NONE: Self = Self(0);
    /// Recursion exceeded [`MAX_ASSOC_DEPTH`].
    pub const DEPTH_LIMIT: Self = Self(AssocIncompleteReason::DepthLimit as u8);
    /// `std::meta::info` was reached but `std::meta` was not found.
    pub const MISSING_STD_META: Self = Self(AssocIncompleteReason::MissingStdMeta as u8);
    /// An associated non-explicit class template specialization was never instantiated.
    pub const UNINSTANTIATED_SPECIALIZATION: Self =
        Self(AssocIncompleteReason::UninstantiatedSpecialization as u8);
    /// An undefined template pattern or specialization prevented inspection.
    pub const INCOMPLETE_CLASS: Self = Self(AssocIncompleteReason::IncompleteClass as u8);
    /// An invalid or error-recovery type was reached.
    pub const INVALID_TYPE: Self = Self(AssocIncompleteReason::InvalidType as u8);
    /// A dependent member on a known class template could not be resolved directly.
    pub const UNRESOLVED_DEPENDENT_MEMBER: Self =
        Self(AssocIncompleteReason::UnresolvedDependentMember as u8);
    /// A dependent class or enclosing template pattern has base specifiers.
    pub const DEPENDENT_BASES: Self = Self(AssocIncompleteReason::DependentBases as u8);
    /// A class template or member along a dependent path has a visible specialization.
    pub const SPECIALIZED_TEMPLATE: Self = Self(AssocIncompleteReason::SpecializedTemplate as u8);

    /// The raw bitmask.
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// True when no incomplete reason is set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Single-reason bitset for `reason`.
    #[inline]
    pub const fn from_reason(reason: AssocIncompleteReason) -> Self {
        Self(reason as u8)
    }

    /// True when `reason` is set.
    #[inline]
    pub const fn contains(self, reason: AssocIncompleteReason) -> bool {
        self.0 & (reason as u8) != 0
    }

    /// True when every reason in `other` is set.
    #[inline]
    pub const fn contains_all(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Adds `reason` to this set.
    #[inline]
    pub fn insert(&mut self, reason: AssocIncompleteReason) {
        self.0 |= reason as u8;
    }

    /// Iterates over every set [`AssocIncompleteReason`] in declaration order.
    pub fn iter(self) -> impl Iterator<Item = AssocIncompleteReason> {
        AssocIncompleteReason::ALL.into_iter().filter(move |&r| self.contains(r))
    }
}

impl From<AssocIncompleteReason> for AssocIncompleteReasons {
    #[inline]
    fn from(reason: AssocIncompleteReason) -> Self {
        Self::from_reason(reason)
    }
}

impl std::ops::BitOr for AssocIncompleteReasons {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for AssocIncompleteReasons {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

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
    /// Non-empty when the walk stopped early or lacked a definition/lookup
    /// needed to compute the full set (spec/ast.md §29.2, WP-5009).
    incomplete: AssocIncompleteReasons,
    /// The concrete walk left out a part of a type that depends on a
    /// template parameter ([`Self::skipped_dependent`]).
    skipped_dependent: bool,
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

    /// The classes whose direct and indirect bases the walk entered (first
    /// declarations): the classes whose base-specifier choices decide the
    /// associated classes and namespaces.
    #[inline]
    pub fn bases_expanded(&self) -> &[DeclId] {
        &self.bases_expanded
    }

    /// True when per-namespace bringers are tracked on this set.
    #[inline]
    pub fn tracks_bringers(&self) -> bool {
        self.track_bringers
    }

    /// True when the walk stopped early or lacked a definition or lookup
    /// needed to compute the full associated set (spec/ast.md §29.2).
    #[inline]
    pub const fn is_incomplete(&self) -> bool {
        !self.incomplete.is_empty()
    }

    /// True when the walk completed without hitting any early-stop or
    /// missing-definition limit (spec/ast.md §29.2).
    #[inline]
    pub const fn is_complete(&self) -> bool {
        self.incomplete.is_empty()
    }

    /// The bitset of [`AssocIncompleteReason`]s recorded during the walk
    /// ([`AssocIncompleteReasons::NONE`] when [`Self::is_complete`]).
    #[inline]
    pub const fn incomplete_reasons(&self) -> AssocIncompleteReasons {
        self.incomplete
    }

    /// True when [`add_type_associated_concrete`] met a class template
    /// specialization with dependent arguments, a pack expansion, an array
    /// of dependent size or a templated class or enumeration and left it
    /// out ([`add_type_named`] walks into them). Not a reason of
    /// [`Self::is_incomplete`]: the set is the one clang searches.
    #[inline]
    pub const fn skipped_dependent(&self) -> bool {
        self.skipped_dependent
    }

    /// True when every entity of `other` is in this set. For a lookup the
    /// enumerations decide nothing: an enumeration declares no function,
    /// and the namespace or class it brings is compared beside it.
    pub fn contains_all(&self, other: &AssocSet) -> bool {
        other.namespaces.iter().all(|d| self.namespaces.contains(d))
            && other.classes.iter().all(|d| self.classes.contains(d))
            && other.enums.iter().all(|d| self.enums.contains(d))
    }

    #[inline]
    fn mark_incomplete(&mut self, reason: AssocIncompleteReason) {
        self.incomplete.insert(reason);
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
    Assoc { ast, meta: &meta, mode: Mode::Guaranteed }.add_type(t, &mut out, 0, true);
    out
}

/// Like [`associated_entities`], with per-namespace bringer tracking enabled
/// ([`AssocSet::with_bringers`], [`AssocSet::bringers_by_namespace`]).
pub fn associated_entities_with_bringers(ast: &Ast, t: QualType) -> AssocSet {
    let mut out = AssocSet::with_bringers();
    let meta = || std_meta(ast);
    Assoc { ast, meta: &meta, mode: Mode::Guaranteed }.add_type(t, &mut out, 0, true);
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
    Assoc { ast, meta, mode: Mode::Guaranteed }.add_type(t, out, depth, true);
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
    Assoc { ast, meta, mode: Mode::Concrete }.add_type(t, out, depth, false);
}

/// The part [`add_type_associated_concrete`] of a function's type leaves
/// out for an argument that is a template-id: the associated entities of
/// its explicit template arguments `args` ([basic.lookup.argdep]/3, last
/// sentence).
pub fn add_args_associated_concrete(
    ast: &Ast,
    args: ArgListId,
    out: &mut AssocSet,
    meta: &dyn Fn() -> Option<StdMeta>,
) {
    Assoc { ast, meta, mode: Mode::Concrete }.add_args(args, out, 0);
}

/// Like [`add_type_associated_concrete`], for the type of a function
/// template that is a member of an overload-set argument, with what the
/// dependent parts of the type name: for a class template specialization,
/// at any depth, its template's innermost enclosing namespace, the class
/// the template is a member of, and what its template arguments have. This
/// is what g++ 13, 14 and 16 search and clang does not. As in g++, nothing
/// comes from a base or a friend of the template, a member of a dependent
/// type (`typename O<T>::I`), a template template parameter or a
/// `decltype`. The namespace of a templated closure type or local class is
/// added too, and the class a templated closure type is a member of: an
/// argument of the type of one reaches the walk only when an instantiation
/// did not make a type of its own. When that class is a template's, it has
/// no declaration to add and the set is left incomplete.
pub fn add_type_named(
    ast: &Ast,
    t: QualType,
    out: &mut AssocSet,
    meta: &dyn Fn() -> Option<StdMeta>,
) {
    Assoc { ast, meta, mode: Mode::Named }.add_type(t, out, 0, true);
}

/// Adds the class the lambda-expression of closure type `c` is written in,
/// outside of any function body, when there is one (WP-6865).
pub fn add_closure_text_class(ast: &Ast, c: DeclId, out: &mut AssocSet) {
    let class = ast.closure_owner(c).and_then(|o| {
        if is_class_kind(ast.decls.get(o).kind()) { Some(o) } else { ast.decls.get(o).ctx() }
    });
    Assoc { ast, meta: &|| None, mode: Mode::Concrete }.add_closure_class(class, out);
}

/// Adds what a pointer to a member function of class `c` associates beside
/// the function's type ([basic.lookup.argdep]/3): `c` and what it has.
pub fn add_class_associated(
    ast: &Ast,
    c: DeclId,
    out: &mut AssocSet,
    meta: &dyn Fn() -> Option<StdMeta>,
) {
    Assoc { ast, meta, mode: Mode::Concrete }.add_class(c, out, 0);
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
    /// The innermost namespace enclosing the text of the lambda-expression
    /// of closure type `c` ([`Ast::closure_owner`]), as a primary context;
    /// `None` for a non-closure or an unfinished walk. Kiln declares the
    /// closure of an alias template where the alias is used. An inner
    /// lambda's owner can be the call operator of that closure or a
    /// declaration inside it, so follow each enclosing closure back to
    /// its own text before taking the namespace (WP-6876).
    pub fn closure_text_namespace(&self, c: DeclId) -> Option<DeclId> {
        let mut d = self.closure_owner(c)?;
        for _ in 0..MAX_ASSOC_DEPTH {
            let decl = self.decls.get(d);
            if matches!(decl.kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                return Some(self.primary_context(d));
            }
            d = self.closure_owner(d).or_else(|| decl.ctx())?;
        }
        None
    }

    /// The namespace `ns` (a primary context) is an inline namespace of,
    /// through any number of them, or `ns` itself. An associated set holds
    /// it and its inline namespaces together or none of them
    /// ([basic.lookup.argdep]/3).
    pub fn outermost_of_inline(&self, mut ns: DeclId) -> DeclId {
        while self.decls.get(ns).kind() == DeclKind::Namespace
            && self
                .decls
                .namespace(self.first(ns))
                .is_some_and(crate::decl::NamespaceData::is_inline)
            && let Some(p) = self.innermost_namespace(ns)
        {
            ns = p;
        }
        ns
    }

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
    mode: Mode,
}

/// What the walk takes from a type that depends on a template parameter.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Nothing (clang's argument-dependent lookup).
    Concrete,
    /// What every specialization has ([`associated_entities`]).
    Guaranteed,
    /// What the type names ([`add_type_named`]).
    Named,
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

#[derive(Clone, Copy)]
enum ConflictCheck {
    /// No visible partial or explicit specialization redeclares any segment
    /// along the path.
    Clean,
    /// A visible specialization redeclares the leaf with a matching kind: the
    /// primary's guaranteed namespace still holds, and the set is marked
    /// [`AssocIncompleteReason::UnresolvedDependentMember`].
    MatchingRedecl,
    /// A visible specialization conflicts with the primary or could not be
    /// inspected: suppress the primary and record the reasons.
    Suppress(AssocIncompleteReasons),
}

impl ConflictCheck {
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Suppress(a), Self::Suppress(b)) => Self::Suppress(a | b),
            (Self::Suppress(a), Self::MatchingRedecl)
            | (Self::MatchingRedecl, Self::Suppress(a)) => {
                Self::Suppress(a | AssocIncompleteReasons::UNRESOLVED_DEPENDENT_MEMBER)
            }
            (Self::Suppress(a), Self::Clean) | (Self::Clean, Self::Suppress(a)) => {
                Self::Suppress(a)
            }
            (Self::MatchingRedecl, _) | (_, Self::MatchingRedecl) => Self::MatchingRedecl,
            (Self::Clean, Self::Clean) => Self::Clean,
        }
    }
}

impl Assoc<'_> {
    fn kind_of(&self, d: DeclId) -> DeclKind {
        self.ast.decls.get(d).kind()
    }

    /// Whether the walk goes into the parts that depend on a template
    /// parameter.
    fn dependent_parts(&self) -> bool {
        self.mode != Mode::Concrete
    }

    fn is_invalid_or_error_type(&self, t: QualType) -> bool {
        matches!(
            self.ast.types.canonical_view(t),
            TypeView::Invalid | TypeView::Builtin(BuiltinType::Error)
        )
    }

    /// True when class `c` (first decl `f`) is a non-explicit class template
    /// specialization or member class of a specialization whose body could be
    /// instantiated once required (`[temp.inst]/3`). Plain forward-declared
    /// non-template classes and forward-declared explicit specializations
    /// return `false`: they have no bases anywhere in the finished unit, so
    /// their associated set is exact.
    fn is_uninstantiated_spec(&self, c: DeclId, f: DeclId) -> bool {
        let ast = self.ast;
        if let Some((_, s)) =
            ast.spec_info(c).or_else(|| (f != c).then(|| ast.spec_info(f)).flatten())
        {
            return s.kind != SpecKind::ExplicitSpecialization;
        }
        if let Some((_, m)) =
            ast.member_spec_info(c).or_else(|| (f != c).then(|| ast.member_spec_info(f)).flatten())
        {
            return m.kind != SpecKind::ExplicitSpecialization;
        }
        ast.instantiated_from(c).is_some() || (f != c && ast.instantiated_from(f).is_some())
    }

    /// Adds a concrete (non-templated) enumeration `d` ([basic.lookup.argdep]/3.4,
    /// C++23 /3.3): its innermost enclosing namespace and enclosing class.
    fn add_concrete_enum(&self, d: DeclId, out: &mut AssocSet) {
        let ast = self.ast;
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
        if let Some((_, s)) =
            ast.spec_info(c).or_else(|| (f != c).then(|| ast.spec_info(f)).flatten())
        {
            self.add_args(s.args, out, depth + 1);
        }
        let mut stack = Vec::new();
        if !out.bases_expanded.contains(&f) {
            out.bases_expanded.push(f);
            if let Some(def) = ast.definition(c) {
                stack.push(def);
            } else if self.is_uninstantiated_spec(c, f) {
                out.mark_incomplete(AssocIncompleteReason::UninstantiatedSpecialization);
            }
        }
        while let Some(x) = stack.pop() {
            for b in ast.decls.bases(x, &ast.lists) {
                if let Some(b) = ast.types.as_record(b.ty) {
                    if !self.is_templated_entity(b, out) {
                        self.add_class_only(b, out);
                        let bf = ast.first(b);
                        if !out.bases_expanded.contains(&bf) {
                            out.bases_expanded.push(bf);
                            if let Some(def) = ast.definition(b) {
                                stack.push(def);
                            } else if self.is_uninstantiated_spec(b, bf) {
                                out.mark_incomplete(
                                    AssocIncompleteReason::UninstantiatedSpecialization,
                                );
                            }
                        }
                    }
                } else if self.is_invalid_or_error_type(b.ty) {
                    out.mark_incomplete(AssocIncompleteReason::InvalidType);
                }
            }
        }
    }

    /// Adds `p`, what a closure type is a member of, when it is a class;
    /// one that belongs to a template cannot be named.
    fn add_closure_class(&self, p: Option<DeclId>, out: &mut AssocSet) {
        let Some(p) = p.filter(|&p| is_class_kind(self.kind_of(p))) else { return };
        if self.is_templated_entity(p, out) {
            out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
        } else {
            self.add_class_only(p, out);
        }
    }

    fn add_template_arg(&self, n: TemplateNameId, out: &mut AssocSet, depth: u32) {
        if depth > MAX_ASSOC_DEPTH {
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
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
                    && !self.is_templated_entity(p, out)
                {
                    self.add_class_only(p, out);
                }
                self.add_entity_ns(d, ast.first(d), out);
            }
            TemplateName::DependentIdentifier { nns, name } if self.mode == Mode::Guaranteed => {
                self.add_dependent_type_template_arg(nns, name, out, depth + 1);
            }
            TemplateName::SubstTemplateTemplateParmPack { args, .. }
                if self.mode == Mode::Guaranteed =>
            {
                self.add_args(args, out, depth + 1);
            }
            _ => {}
        }
    }

    fn add_args(&self, l: ArgListId, out: &mut AssocSet, depth: u32) {
        if depth > MAX_ASSOC_DEPTH {
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
            return;
        }
        let ast = self.ast;
        for a in ast.types.args(l) {
            match a.view() {
                ArgView::Type(t) => self.add_type(t, out, depth + 1, false),
                ArgView::Template(n) => self.add_template_arg(n, out, depth),
                ArgView::Pack(p) => self.add_args(p, out, depth + 1),
                ArgView::Null
                | ArgView::Value { .. }
                | ArgView::TemplateExpansion { .. }
                | ArgView::Expr { .. }
                | ArgView::Profile(_) => {}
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
    fn is_templated_entity(&self, mut d: DeclId, out: &mut AssocSet) -> bool {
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
            let Some(p) = next else { return false };
            d = p;
        }
        out.mark_incomplete(AssocIncompleteReason::DepthLimit);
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
    fn templated_root_of(
        &self,
        mut c: DeclId,
        out: &mut AssocSet,
    ) -> Option<(DeclId, Vec<DepStep>)> {
        let ast = self.ast;
        let mut root: Option<DeclId> = None;
        let mut rev = Vec::new();
        let mut finished = false;
        for _ in 0..MAX_ASSOC_DEPTH {
            if let Some(first_ct) = self.templated_owner_template(c) {
                if let Some(p) = ast.decls.get(first_ct).ctx()
                    && is_class_kind(self.kind_of(p))
                    && self.is_templated_entity(p, out)
                {
                    let sym = ast.decls.get(first_ct).name().as_ident()?;
                    rev.push(DepStep::MemberTemplate(sym));
                    c = p;
                    continue;
                }
                root = Some(first_ct);
                finished = true;
                break;
            }
            let Some(p) = ast.decls.get(c).ctx() else {
                finished = true;
                break;
            };
            if is_class_kind(self.kind_of(p)) {
                let sym = ast.decls.get(c).name().as_ident()?;
                rev.push(DepStep::Member(sym));
                c = p;
            } else {
                finished = true;
                break;
            }
        }
        if !finished {
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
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

    /// Checks whether any visible partial specialization, explicit
    /// specialization, explicit member-class specialization, or member class
    /// template specialization reachable from class template `ct` along `path`
    /// redeclares or conflicts with `expected` at the leaf (or lacks a
    /// definition / hits [`MAX_ASSOC_DEPTH`]).
    fn check_template_conflicts(
        &self,
        ct: DeclId,
        path: &[DepStep],
        expected: DepMemberKind,
        is_specialized: bool,
        depth: u32,
    ) -> ConflictCheck {
        if path.is_empty() {
            return ConflictCheck::Clean;
        }
        if depth > MAX_ASSOC_DEPTH {
            return ConflictCheck::Suppress(AssocIncompleteReasons::DEPTH_LIMIT);
        }
        let ast = self.ast;
        let first_ct = ast.first(ct);
        let explicit_member_ct = is_specialized
            || ast
                .member_spec_info(first_ct)
                .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization);

        let mut res = ConflictCheck::Clean;

        if let Some(pat) = ast.template_info(first_ct).and_then(|i| i.pattern) {
            if let Some(pat_def) = ast.definition(pat) {
                res = res.merge(self.check_scope_conflicts(
                    pat_def,
                    path,
                    expected,
                    explicit_member_ct,
                    depth + 1,
                ));
            } else if explicit_member_ct {
                res = res.merge(ConflictCheck::Suppress(AssocIncompleteReasons::INCOMPLETE_CLASS));
            }
        } else if explicit_member_ct {
            res = res.merge(ConflictCheck::Suppress(AssocIncompleteReasons::INCOMPLETE_CLASS));
        }

        for &pi in ast.templates.partials_of(first_ct) {
            if let Some(p) = ast.templates.partial(pi) {
                if let Some(def) = ast.definition(p.partial) {
                    res =
                        res.merge(self.check_scope_conflicts(def, path, expected, true, depth + 1));
                } else {
                    res = res
                        .merge(ConflictCheck::Suppress(AssocIncompleteReasons::INCOMPLETE_CLASS));
                }
            }
        }

        for &spec in ast.templates.specs_of(first_ct) {
            let explicit = ast
                .spec_info(spec)
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization);
            if let Some(def) = ast.definition(spec) {
                res =
                    res.merge(self.check_scope_conflicts(def, path, expected, explicit, depth + 1));
            } else if explicit {
                res = res.merge(ConflictCheck::Suppress(AssocIncompleteReasons::INCOMPLETE_CLASS));
            }
        }
        res
    }

    /// Walks one segment of `path` inside record definition `cur_def`.
    fn check_scope_conflicts(
        &self,
        cur_def: DeclId,
        path: &[DepStep],
        expected: DepMemberKind,
        is_specialized: bool,
        depth: u32,
    ) -> ConflictCheck {
        if depth > MAX_ASSOC_DEPTH {
            return ConflictCheck::Suppress(AssocIncompleteReasons::DEPTH_LIMIT);
        }
        let Some((&step, rest)) = path.split_first() else {
            return ConflictCheck::Clean;
        };
        let ast = self.ast;
        let name = match step {
            DepStep::Member(s) | DepStep::MemberTemplate(s) => s,
        };
        let found = ast.lookup_local(cur_def, DeclName::ident(name));
        if found.is_empty() {
            return if is_specialized && ast.decls.bases(cur_def, &ast.lists).next().is_some() {
                ConflictCheck::Suppress(AssocIncompleteReasons::UNRESOLVED_DEPENDENT_MEMBER)
            } else {
                ConflictCheck::Clean
            };
        }
        if rest.is_empty() {
            let matches = found.iter().any(|d| self.matches_dep_member_kind(d, expected));
            return if !matches {
                ConflictCheck::Suppress(AssocIncompleteReasons::UNRESOLVED_DEPENDENT_MEMBER)
            } else if is_specialized {
                ConflictCheck::MatchingRedecl
            } else {
                ConflictCheck::Clean
            };
        }
        match step {
            DepStep::Member(_) => {
                let Some(member) = found.iter().find(|&d| is_class_kind(self.kind_of(d))) else {
                    return ConflictCheck::Suppress(
                        AssocIncompleteReasons::UNRESOLVED_DEPENDENT_MEMBER,
                    );
                };
                let explicit_member = ast
                    .member_spec_info(ast.first(member))
                    .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization);
                let specialized_next = is_specialized || explicit_member;
                if let Some(m_def) = ast.definition(member) {
                    self.check_scope_conflicts(m_def, rest, expected, specialized_next, depth + 1)
                } else if specialized_next {
                    ConflictCheck::Suppress(AssocIncompleteReasons::INCOMPLETE_CLASS)
                } else {
                    ConflictCheck::Clean
                }
            }
            DepStep::MemberTemplate(_) => {
                let Some(member_ct) =
                    found.iter().find(|&d| self.kind_of(d) == DeclKind::ClassTemplate)
                else {
                    return ConflictCheck::Suppress(
                        AssocIncompleteReasons::UNRESOLVED_DEPENDENT_MEMBER,
                    );
                };
                self.check_template_conflicts(member_ct, rest, expected, is_specialized, depth + 1)
            }
        }
    }

    fn resolve_record_member_def(&self, r: DeclId, out: &mut AssocSet) -> Option<DeclId> {
        if let Some(def) = self.ast.definition(r) {
            return Some(def);
        }
        let reason = if self.is_uninstantiated_spec(r, self.ast.first(r)) {
            AssocIncompleteReason::UninstantiatedSpecialization
        } else {
            AssocIncompleteReason::IncompleteClass
        };
        out.mark_incomplete(reason);
        None
    }

    fn resolve_dependent_member_class(
        &self,
        inner_nns: NnsId,
        inner_name: Symbol,
        out: &mut AssocSet,
        depth: u32,
    ) -> Option<DepNnsClass> {
        let ast = self.ast;
        let mut parent = self.resolve_dependent_nns_class(inner_nns, out, depth)?;
        if let Some((_, path)) = &mut parent.root_ct {
            path.push(DepStep::Member(inner_name));
        }
        let Some(mid) = ast
            .lookup_local(parent.def, DeclName::ident(inner_name))
            .iter()
            .find(|&d| is_class_kind(self.kind_of(d)) && ast.first(d) != ast.first(parent.def))
        else {
            out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
            return None;
        };
        let mid_def = self.resolve_record_member_def(mid, out)?;
        Some(DepNnsClass { def: mid_def, root_ct: parent.root_ct })
    }

    /// Resolves a dependent nested-name-specifier `nns` rooted at a known class
    /// template specialization (`Outer<T>::`, `Outer<T>::Mid::`,
    /// `Outer<T>::template Nested<U>::`). Returns `None` for bare template
    /// parameters (`T::`) or template template parameters (`TT<T>::`), and
    /// marks `out` incomplete whenever a known template pattern or intermediate
    /// direct member cannot be resolved.
    fn resolve_dependent_nns_class(
        &self,
        nns: NnsId,
        out: &mut AssocSet,
        depth: u32,
    ) -> Option<DepNnsClass> {
        if depth > MAX_ASSOC_DEPTH {
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
            return None;
        }
        let ast = self.ast;
        match ast.types.nns_view(nns) {
            Nns::Identifier { prefix: Some(inner_nns), name: inner_name } => {
                self.resolve_dependent_member_class(inner_nns, inner_name, out, depth + 1)
            }
            Nns::Type { ty, .. } => match ast.types.canonical_view(ty) {
                TypeView::TemplateSpecialization { name, args, alias: false, .. } => {
                    let cn = ast.types.canonical_template_name(name);
                    if matches!(
                        ast.types.template_name_view(cn),
                        TemplateName::SubstTemplateTemplateParmPack { .. }
                    ) {
                        out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
                        return None;
                    }
                    let ct = ast.types.template_decl(name)?;
                    if self.kind_of(ct) != DeclKind::ClassTemplate {
                        return None;
                    }
                    self.check_class_template_args_allowlist(ct, args, out);
                    let Some(pat_def) = ast
                        .template_info(ct)
                        .and_then(|i| i.pattern)
                        .and_then(|p| ast.definition(p))
                    else {
                        out.mark_incomplete(AssocIncompleteReason::IncompleteClass);
                        return None;
                    };
                    let root_ct = self
                        .templated_root_of(pat_def, out)
                        .or_else(|| Some((ast.first(ct), Vec::new())));
                    Some(DepNnsClass { def: pat_def, root_ct })
                }
                TypeView::TemplateSpecialization { name, alias: true, .. } => {
                    if ast.types.template_decl(name).is_some() {
                        out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
                    }
                    None
                }
                TypeView::DependentName { nns: inner_nns, name: inner_name, .. } => {
                    self.resolve_dependent_member_class(inner_nns, inner_name, out, depth + 1)
                }
                TypeView::DependentTemplateSpecialization {
                    nns: inner_nns,
                    name: inner_name,
                    args: inner_args,
                    ..
                } => {
                    let mut parent = self.resolve_dependent_nns_class(inner_nns, out, depth + 1)?;
                    if let Some((_, path)) = &mut parent.root_ct {
                        path.push(DepStep::MemberTemplate(inner_name));
                    }
                    let Some(inner_ct) = ast
                        .lookup_local(parent.def, DeclName::ident(inner_name))
                        .iter()
                        .find(|&d| self.kind_of(d) == DeclKind::ClassTemplate)
                    else {
                        out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
                        return None;
                    };
                    self.check_dep_member_template_args_allowlist(inner_ct, inner_args, out);
                    let Some(pat_def) = ast
                        .template_info(inner_ct)
                        .and_then(|i| i.pattern)
                        .and_then(|p| ast.definition(p))
                    else {
                        out.mark_incomplete(AssocIncompleteReason::IncompleteClass);
                        return None;
                    };
                    let root_ct =
                        parent.root_ct.or_else(|| Some((ast.first(inner_ct), Vec::new())));
                    Some(DepNnsClass { def: pat_def, root_ct })
                }
                TypeView::Record(r) => {
                    let def = self.resolve_record_member_def(r, out)?;
                    let root_ct = self.templated_root_of(def, out);
                    Some(DepNnsClass { def, root_ct })
                }
                TypeView::Invalid | TypeView::Builtin(BuiltinType::Error) => {
                    out.mark_incomplete(AssocIncompleteReason::InvalidType);
                    None
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Allow-list check for a record definition `r` (not a template root):
    /// must be defined (else `IncompleteClass`) and have zero base specifiers
    /// (else `DependentBases`).
    fn check_record_pattern_allowlist(&self, r: DeclId, out: &mut AssocSet) {
        if let Some(def) = self.ast.definition(r) {
            if self.ast.decls.bases(def, &self.ast.lists).next().is_some() {
                out.mark_incomplete(AssocIncompleteReason::DependentBases);
            }
        } else {
            out.mark_incomplete(AssocIncompleteReason::IncompleteClass);
        }
    }

    /// Allow-list check for a dependent class template `ct` and every
    /// enclosing templated class/template up to the outermost class template
    /// root (spec/ast.md §29.2, WP-5009).
    fn check_dependent_template_allowlist(&self, ct: DeclId, out: &mut AssocSet) {
        let first_ct = self.ast.first(ct);
        let Some(pat) = self.ast.template_info(first_ct).and_then(|i| i.pattern) else {
            out.mark_incomplete(AssocIncompleteReason::IncompleteClass);
            return;
        };
        if let Some((root_ct, path)) = self.templated_root_of(pat, out) {
            self.check_template_allowlist(root_ct, &path, out, 0);
        } else {
            self.check_template_allowlist(first_ct, &[], out, 0);
        }
    }

    /// Allow-list check for class template `ct` and every member step along
    /// `path`: (a) every pattern along the path is defined and has zero base
    /// specifiers; (b) the TU has no partial specialization, explicit
    /// specialization, or explicit member / member-template specialization of
    /// `ct` or any step along `path`. Ordinary implicit instantiations with no
    /// explicit member specializations inside them do not mark.
    fn check_template_allowlist(
        &self,
        ct: DeclId,
        path: &[DepStep],
        out: &mut AssocSet,
        depth: u32,
    ) {
        if depth > MAX_ASSOC_DEPTH {
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
            return;
        }
        let ast = self.ast;
        let first_ct = ast.first(ct);

        // (a) Primary pattern must be defined and have no base specifiers.
        let pat_def = ast.template_info(first_ct).and_then(|i| i.pattern).and_then(|p| {
            let def = ast.definition(p);
            if let Some(d) = def
                && ast.decls.bases(d, &ast.lists).next().is_some()
            {
                out.mark_incomplete(AssocIncompleteReason::DependentBases);
            }
            def
        });
        if pat_def.is_none() {
            out.mark_incomplete(AssocIncompleteReason::IncompleteClass);
        }

        // (b) No partial specializations or explicit specializations of `ct`.
        if !ast.templates.partials_of(first_ct).is_empty() {
            out.mark_incomplete(AssocIncompleteReason::SpecializedTemplate);
        }
        for &spec in ast.templates.specs_of(first_ct) {
            let sf = ast.first(spec);
            if ast
                .spec_info(spec)
                .or_else(|| (sf != spec).then(|| ast.spec_info(sf)).flatten())
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization)
            {
                out.mark_incomplete(AssocIncompleteReason::SpecializedTemplate);
            }
        }

        if !path.is_empty() {
            if let Some(def) = pat_def {
                self.check_pattern_scope_allowlist(def, path, out, depth + 1);
            }
            for &spec in ast.templates.specs_of(first_ct) {
                if let Some(spec_def) = ast.definition(spec) {
                    self.check_inst_scope_for_member_specs(spec_def, path, out, depth + 1);
                }
            }
        }
    }

    /// Walks `path` through primary pattern record definition `cur_def` to
    /// verify rule (a) (defined, zero base specifiers) and rule (b) on any
    /// nested member class template along `path`.
    fn check_pattern_scope_allowlist(
        &self,
        cur_def: DeclId,
        path: &[DepStep],
        out: &mut AssocSet,
        depth: u32,
    ) {
        if depth > MAX_ASSOC_DEPTH {
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
            return;
        }
        let Some((&step, rest)) = path.split_first() else {
            return;
        };
        let ast = self.ast;
        match step {
            DepStep::Member(name) => {
                if let Some(m) = ast
                    .lookup_local(cur_def, DeclName::ident(name))
                    .iter()
                    .find(|&d| is_class_kind(self.kind_of(d)) && ast.first(d) != ast.first(cur_def))
                {
                    if let Some(m_def) = ast.definition(m) {
                        if ast.decls.bases(m_def, &ast.lists).next().is_some() {
                            out.mark_incomplete(AssocIncompleteReason::DependentBases);
                        }
                        if !rest.is_empty() {
                            self.check_pattern_scope_allowlist(m_def, rest, out, depth + 1);
                        }
                    } else {
                        out.mark_incomplete(AssocIncompleteReason::IncompleteClass);
                    }
                }
            }
            DepStep::MemberTemplate(name) => {
                if let Some(m_ct) = ast
                    .lookup_local(cur_def, DeclName::ident(name))
                    .iter()
                    .find(|&d| self.kind_of(d) == DeclKind::ClassTemplate)
                {
                    self.check_template_allowlist(m_ct, rest, out, depth + 1);
                }
            }
        }
    }

    /// Scans an instantiated/specialized enclosing class `inst_def` along
    /// `path` for any explicit member class specialization, explicit member
    /// class template specialization, or partial/explicit specialization of an
    /// instantiated member class template.
    fn check_inst_scope_for_member_specs(
        &self,
        inst_def: DeclId,
        path: &[DepStep],
        out: &mut AssocSet,
        depth: u32,
    ) {
        if depth > MAX_ASSOC_DEPTH {
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
            return;
        }
        let Some((&step, rest)) = path.split_first() else {
            return;
        };
        let ast = self.ast;
        match step {
            DepStep::Member(name) => {
                for d in ast.lookup_local(inst_def, DeclName::ident(name)).iter() {
                    let df = ast.first(d);
                    if ast
                        .member_spec_info(df)
                        .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
                    {
                        out.mark_incomplete(AssocIncompleteReason::SpecializedTemplate);
                    }
                    if !rest.is_empty()
                        && is_class_kind(self.kind_of(d))
                        && let Some(m_def) = ast.definition(d)
                    {
                        self.check_inst_scope_for_member_specs(m_def, rest, out, depth + 1);
                    }
                }
            }
            DepStep::MemberTemplate(name) => {
                for d in ast.lookup_local(inst_def, DeclName::ident(name)).iter() {
                    if !matches!(
                        self.kind_of(d),
                        DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate
                    ) {
                        continue;
                    }
                    let df = ast.first(d);
                    // Explicit specialization of a member class template
                    // (`template<> template<class U> struct D<int>::M {};`)
                    // clears `instantiated_from` via `specialize_member_template`.
                    let pat_explicit =
                        ast.template_info(df).and_then(|i| i.pattern).is_some_and(|p| {
                            ast.member_spec_info(ast.first(p))
                                .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
                        });
                    if ast.instantiated_from(df).is_none()
                        || ast
                            .member_spec_info(df)
                            .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization)
                        || pat_explicit
                    {
                        out.mark_incomplete(AssocIncompleteReason::SpecializedTemplate);
                    }
                    if !ast.templates.partials_of(df).is_empty() {
                        out.mark_incomplete(AssocIncompleteReason::SpecializedTemplate);
                    }
                    for &mspec in ast.templates.specs_of(df) {
                        let mf = ast.first(mspec);
                        if ast
                            .spec_info(mspec)
                            .or_else(|| (mf != mspec).then(|| ast.spec_info(mf)).flatten())
                            .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization)
                        {
                            out.mark_incomplete(AssocIncompleteReason::SpecializedTemplate);
                        }
                        if !rest.is_empty()
                            && let Some(ms_def) = ast.definition(mspec)
                        {
                            self.check_inst_scope_for_member_specs(ms_def, rest, out, depth + 1);
                        }
                    }
                }
            }
        }
    }

    /// True when template argument `a` is a pack expansion, an argument pack,
    /// or a null argument.
    fn is_pack_or_null_template_arg(&self, a: TemplateArg) -> bool {
        match a.view() {
            ArgView::Null | ArgView::Pack(_) | ArgView::TemplateExpansion { .. } => true,
            ArgView::Type(q) => {
                matches!(self.ast.types.canonical_view(q), TypeView::PackExpansion { .. })
            }
            ArgView::Expr { expr, .. } => {
                self.ast.exprs.get(expr).kind() == ExprKind::PackExpansionExpr
            }
            ArgView::Profile(p) => {
                if let Some(expr) = self.ast.types.profile_expr(p) {
                    self.ast.exprs.get(expr).kind() == ExprKind::PackExpansionExpr
                } else {
                    self.ast.types.profile_flags(p).contains(TypeFlags::UNEXPANDED_PACK)
                }
            }
            ArgView::Value { .. } | ArgView::Template(_) => false,
        }
    }

    /// Condition (d) of the dependent-class allow-list (spec/ast.md §29.2):
    /// a dependent member template-id (`typename O<T>::template M<...>`, at
    /// the leaf or an intermediate NNS step) stays unmarked only when `ct`'s
    /// parameter list has no parameter pack, `args` has no pack expansion /
    /// pack / null argument, and `args` supplies every parameter of `ct` so no
    /// default template argument is omitted.
    fn check_dep_member_template_args_allowlist(
        &self,
        ct: DeclId,
        args: ArgListId,
        out: &mut AssocSet,
    ) {
        let ast = self.ast;
        let Some(info) = ast.template_info(ast.first(ct)) else {
            out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
            return;
        };
        let params = ast.templates.param_list(info.params).params;
        let mut param_count = 0usize;
        for p in ast.lists.iter::<DeclId>(params) {
            if ast.template_parm(p).is_some_and(|i| i.pack) {
                out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
                return;
            }
            param_count += 1;
        }
        let written = ast.types.args(args);
        if written.len() != param_count
            || written.iter().any(|&a| self.is_pack_or_null_template_arg(a))
        {
            out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
        }
    }

    /// Checks whether a top-level dependent class template specialization
    /// (`TypeView::TemplateSpecialization`) has every non-pack parameter
    /// supplied in its canonical `args` (if a pack expansion or an
    /// unsubstitutable default prevented default materialization, marks
    /// `UnresolvedDependentMember`).
    fn check_class_template_args_allowlist(&self, ct: DeclId, args: ArgListId, out: &mut AssocSet) {
        let ast = self.ast;
        let Some(info) = ast.template_info(ast.first(ct)) else {
            out.mark_incomplete(AssocIncompleteReason::IncompleteClass);
            return;
        };
        let params = ast.templates.param_list(info.params).params;
        let non_pack_params = ast
            .lists
            .iter::<DeclId>(params)
            .filter(|&p| !ast.template_parm(p).is_some_and(|i| i.pack))
            .count();
        let written = ast.types.args(args);
        let leading_non_pack =
            written.iter().take_while(|&&a| !self.is_pack_or_null_template_arg(a)).count();
        if leading_non_pack < non_pack_params {
            out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
        }
    }

    /// [basic.lookup.argdep]/3.2 for a dependent specialization of class
    /// template `ct`: every specialization shares `ct`'s innermost enclosing
    /// namespace (with `ct` as bringer) and, if `ct` is a member of a concrete
    /// non-templated enclosing class, that enclosing class.
    fn add_class_template(&self, ct: DeclId, args: ArgListId, out: &mut AssocSet, depth: u32) {
        let ast = self.ast;
        self.check_dependent_template_allowlist(ct, out);
        self.check_class_template_args_allowlist(ct, args, out);
        if let Some(p) = ast.decls.get(ct).ctx()
            && is_class_kind(self.kind_of(p))
            && !self.is_templated_entity(p, out)
        {
            self.add_class_only(p, out);
        }
        self.add_entity_ns(ct, ast.first(ct), out);
        self.add_args(args, out, depth + 1);
    }

    /// What the dependent specialization of class template `ct` with `args`
    /// names ([`add_type_named`]).
    fn add_named_template(&self, ct: DeclId, args: ArgListId, out: &mut AssocSet, depth: u32) {
        let ast = self.ast;
        if let Some(p) = ast.decls.get(ct).ctx()
            && is_class_kind(self.kind_of(p))
            && !self.is_templated_entity(p, out)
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
            self.check_dependent_template_allowlist(ct, out);
            if let Some(p) = ast.decls.get(ct).ctx()
                && is_class_kind(self.kind_of(p))
                && !self.is_templated_entity(p, out)
            {
                self.add_class_only(p, out);
            }
            self.add_entity_ns(ct, ct, out);
            return;
        }
        if let Some((root_ct, path)) = self.templated_root_of(d, out) {
            self.check_template_allowlist(root_ct, &path, out, 0);
        } else {
            self.check_record_pattern_allowlist(d, out);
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

    /// Runs the specialization-conflict check AND the dependent-class
    /// allow-list on `owner.root_ct` after pushing `step`. Returns `true` when
    /// the primary's guaranteed namespace still holds, or `false` after
    /// recording suppression reasons into `out`.
    fn verify_dep_member_conflicts(
        &self,
        owner: &mut DepNnsClass,
        step: DepStep,
        expected: DepMemberKind,
        leaf: DeclId,
        out: &mut AssocSet,
    ) -> bool {
        if let Some((ct, path)) = &mut owner.root_ct {
            path.push(step);
            let keep = match self.check_template_conflicts(*ct, path, expected, false, 0) {
                ConflictCheck::Clean => true,
                ConflictCheck::MatchingRedecl => {
                    out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
                    true
                }
                ConflictCheck::Suppress(reasons) => {
                    out.incomplete |= reasons;
                    false
                }
            };
            self.check_template_allowlist(*ct, path, out, 0);
            keep
        } else {
            self.check_record_pattern_allowlist(owner.def, out);
            if is_class_kind(self.kind_of(leaf)) {
                self.check_record_pattern_allowlist(leaf, out);
            } else if self.kind_of(leaf) == DeclKind::ClassTemplate {
                self.check_template_allowlist(leaf, &[], out, 0);
            }
            true
        }
    }

    /// [basic.lookup.argdep]/3.2–/3.4 for a dependent member type
    /// `typename Outer<T>::Inner` (or `Outer<T>::Mid::Inner`): resolves ONLY
    /// direct nested classes or enumerations declared locally in the pattern
    /// (`lookup_local`) with no conflicting specialization, and leaves `out`
    /// unmarked ONLY when the allow-list holds across every enclosing class
    /// template and the leaf itself. Does not expand `Outer`'s template
    /// arguments.
    fn add_dependent_name(&self, nns: NnsId, name: Symbol, out: &mut AssocSet, depth: u32) {
        let ast = self.ast;
        let Some(mut owner) = self.resolve_dependent_nns_class(nns, out, depth) else {
            return;
        };
        let Some(member) = ast.lookup_local(owner.def, DeclName::ident(name)).iter().find(|&d| {
            self.matches_dep_member_kind(d, DepMemberKind::ClassOrEnum)
                && ast.first(d) != ast.first(owner.def)
        }) else {
            out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
            return;
        };
        if !self.verify_dep_member_conflicts(
            &mut owner,
            DepStep::Member(name),
            DepMemberKind::ClassOrEnum,
            member,
            out,
        ) {
            return;
        }
        self.add_entity_ns(member, ast.first(member), out);
        let enclosing_bringer =
            self.templated_owner_template(owner.def).unwrap_or_else(|| ast.first(owner.def));
        self.add_entity_ns(owner.def, enclosing_bringer, out);
    }

    /// [basic.lookup.argdep]/3.3 (C++23 /3.2; P2841R7) for a dependent type
    /// template template argument `nns::template name` (e.g.
    /// `WT<Outer<T>::template Nested, T>`): resolves ONLY direct member class
    /// or alias templates declared locally in the pattern, leaving direct
    /// non-type templates (`VarTemplate`, `Concept`) unmarked per Note 3 and
    /// applying the dependent-class allow-list to all enclosing templates and
    /// specializations along the path.
    fn add_dependent_type_template_arg(
        &self,
        nns: NnsId,
        name: Symbol,
        out: &mut AssocSet,
        depth: u32,
    ) {
        let ast = self.ast;
        let Some(mut owner) = self.resolve_dependent_nns_class(nns, out, depth) else {
            return;
        };
        let local = ast.lookup_local(owner.def, DeclName::ident(name));
        if let Some(member_tt) =
            local.iter().find(|&d| self.matches_dep_member_kind(d, DepMemberKind::TypeTemplate))
        {
            if !self.verify_dep_member_conflicts(
                &mut owner,
                DepStep::MemberTemplate(name),
                DepMemberKind::TypeTemplate,
                member_tt,
                out,
            ) {
                return;
            }
            self.add_entity_ns(member_tt, ast.first(member_tt), out);
            return;
        }
        // Per C++26 [basic.lookup.argdep]/3.3 Note 3, variable templates and
        // concepts never contribute to associated entities.
        if local
            .iter()
            .any(|d| matches!(self.kind_of(d), DeclKind::VarTemplate | DeclKind::Concept))
        {
            return;
        }
        out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
    }

    /// [basic.lookup.argdep]/3.3 (C++23 /3.2) for
    /// `typename Outer<T>::template Nested<U>`: resolves ONLY a direct member
    /// class template declared locally in the pattern (contributing `Nested`'s
    /// namespace and `Nested`'s own template arguments, not `Outer`'s),
    /// leaving `out` unmarked ONLY when the allow-list holds across every
    /// enclosing class template and `Nested` itself.
    fn add_dependent_template_spec(
        &self,
        nns: NnsId,
        name: Symbol,
        args: ArgListId,
        out: &mut AssocSet,
        depth: u32,
    ) {
        let ast = self.ast;
        let Some(mut owner) = self.resolve_dependent_nns_class(nns, out, depth) else {
            return;
        };
        let Some(member_ct) = ast
            .lookup_local(owner.def, DeclName::ident(name))
            .iter()
            .find(|&d| self.matches_dep_member_kind(d, DepMemberKind::ClassTemplate))
        else {
            out.mark_incomplete(AssocIncompleteReason::UnresolvedDependentMember);
            return;
        };
        if !self.verify_dep_member_conflicts(
            &mut owner,
            DepStep::MemberTemplate(name),
            DepMemberKind::ClassTemplate,
            member_ct,
            out,
        ) {
            return;
        }
        self.check_dep_member_template_args_allowlist(member_ct, args, out);
        self.add_entity_ns(member_ct, ast.first(member_ct), out);
        self.add_args(args, out, depth + 1);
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
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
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
    /// [`MAX_ASSOC_DEPTH`] (recording [`AssocIncompleteReason::DepthLimit`]
    /// on `out` when depth-truncated).
    fn collect_pack_type_elements(
        &self,
        l: ArgListId,
        elems: &mut Vec<QualType>,
        out: &mut AssocSet,
        depth: u32,
    ) -> bool {
        if depth > MAX_ASSOC_DEPTH {
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
            return false;
        }
        for a in self.ast.types.args(l) {
            match a.view() {
                ArgView::Type(t) => elems.push(t),
                ArgView::Pack(inner) => {
                    if !self.collect_pack_type_elements(inner, elems, out, depth + 1) {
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
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
            return;
        }
        let TypeView::SubstTemplateTypeParmPack { pack, .. } =
            self.ast.types.canonical_view(pattern)
        else {
            return;
        };
        let mut elems = Vec::new();
        if !self.collect_pack_type_elements(pack, &mut elems, out, depth + 1) || elems.is_empty() {
            return;
        }

        let eval_elem = |ty: QualType| {
            let mut s =
                if out.track_bringers { AssocSet::with_bringers() } else { AssocSet::default() };
            self.add_type(ty, &mut s, depth + 1, false);
            s
        };

        let mut common = eval_elem(elems[0]);
        let mut common_incomplete = common.incomplete;
        let mut ns_bringers =
            if out.track_bringers { common.bringers_by_namespace() } else { Vec::new() };

        for &ty in &elems[1..] {
            if common.namespaces.is_empty()
                && common.classes.is_empty()
                && common.enums.is_empty()
                && common_incomplete.is_empty()
            {
                return;
            }
            let next = eval_elem(ty);
            if next.namespaces.is_empty()
                && next.classes.is_empty()
                && next.enums.is_empty()
                && next.incomplete.is_empty()
            {
                // An element whose complete associated set is empty makes the
                // intersection across the pack empty and complete regardless of
                // any earlier element's truncation.
                return;
            }
            common_incomplete |= next.incomplete;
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

        out.incomplete |= common_incomplete;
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
            out.mark_incomplete(AssocIncompleteReason::DepthLimit);
            return;
        }
        let ast = self.ast;
        match ast.types.canonical_view(t) {
            TypeView::Invalid | TypeView::Builtin(BuiltinType::Error) => {
                out.mark_incomplete(AssocIncompleteReason::InvalidType);
            }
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
                if self.mode == Mode::Named
                    || (self.mode == Mode::Guaranteed && allow_pack_expansion) =>
            {
                self.add_type(pattern, out, depth + 1, false);
            }
            TypeView::PackIndexing { pattern, selected, .. } if self.dependent_parts() => {
                if let Some(s) = selected {
                    self.add_type(s, out, depth + 1, false);
                } else {
                    self.add_pack_indexing(pattern, out, depth);
                }
            }
            TypeView::SubstTemplateTypeParmPack { pack, .. } if self.dependent_parts() => {
                self.add_args(pack, out, depth + 1);
            }
            TypeView::TypeOf { operand: TypeOfOperand::Type(inner), .. }
                if self.mode == Mode::Guaranteed =>
            {
                self.add_type(inner, out, depth + 1, false);
            }
            TypeView::ConstantArray(a) => self.add_type(a.elem, out, depth + 1, false),
            TypeView::VariableArray { elem, .. } => self.add_type(elem, out, depth + 1, false),
            TypeView::DependentSizedArray { elem, .. } if self.dependent_parts() => {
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
                if self.is_templated_entity(d, out) {
                    match self.mode {
                        Mode::Concrete => out.skipped_dependent = true,
                        Mode::Guaranteed => self.add_templated_record(d, out, depth),
                        Mode::Named => {
                            self.add_entity_ns(d, ast.first(d), out);
                            if ast.closure_lambda(d).is_some() {
                                self.add_closure_class(ast.decls.get(d).ctx(), out);
                                // The named walk skips the closure itself. A lambda
                                // in a parameter type can be written in a different
                                // namespace from the one where the alias is used.
                                if let Some(ns) = ast.closure_text_namespace(d) {
                                    self.add_namespace(ns, Some(ast.first(d)), out);
                                } else {
                                    // Pass the unresolved closure to the text walk
                                    // so it withholds the whole list even if the
                                    // use-site namespace was already searched.
                                    self.add_class_only(d, out);
                                }
                            }
                        }
                    }
                } else {
                    self.add_class(d, out, depth);
                }
            }
            TypeView::Enum(d) => {
                if self.is_templated_entity(d, out) {
                    match self.mode {
                        Mode::Concrete => out.skipped_dependent = true,
                        Mode::Guaranteed => self.add_templated_enum(d, out),
                        Mode::Named => self.add_entity_ns(d, ast.first(d), out),
                    }
                } else {
                    self.add_concrete_enum(d, out);
                }
            }
            TypeView::TemplateSpecialization { name, args, alias: false, .. }
                if self.mode == Mode::Named =>
            {
                let cn = ast.types.canonical_template_name(name);
                if let TemplateName::Template(d) = ast.types.template_name_view(cn)
                    && self.kind_of(d) == DeclKind::ClassTemplate
                {
                    self.add_named_template(d, args, out, depth);
                }
            }
            TypeView::TemplateSpecialization { name, args, alias: false, .. }
                if self.mode == Mode::Guaranteed =>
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
            TypeView::DependentName { nns, name, .. } if self.mode == Mode::Guaranteed => {
                self.add_dependent_name(nns, name, out, depth);
            }
            TypeView::DependentTemplateSpecialization { nns, name, args, .. }
                if self.mode == Mode::Guaranteed =>
            {
                self.add_dependent_template_spec(nns, name, args, out, depth);
            }
            // /3.1 (P2996R13): the associated set of std::meta::info is the
            // enumeration std::meta::operators, so std::meta is its
            // associated namespace and an unqualified `type_of(r)` finds
            // std::meta::type_of.
            TypeView::Builtin(BuiltinType::MetaInfo) => {
                if let Some(m) = (self.meta)() {
                    let bringer = m.operators.map(|e| ast.first(e));
                    if let Some(f) = bringer
                        && !out.enums.contains(&f)
                    {
                        out.enums.push(f);
                    }
                    self.add_namespace(m.ns, bringer, out);
                } else {
                    out.mark_incomplete(AssocIncompleteReason::MissingStdMeta);
                }
            }
            TypeView::TemplateSpecialization { .. }
            | TypeView::PackExpansion { .. }
            | TypeView::PackIndexing { .. }
            | TypeView::SubstTemplateTypeParmPack { .. }
            | TypeView::DependentSizedArray { .. } => out.skipped_dependent = true,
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
    fn a_templated_closure_owner_leaves_the_walk_incomplete() {
        let symbols = Arc::new(Interner::new());
        let name = DeclName::ident(symbols.intern("Owner"));
        let mut ast = Ast::new(symbols, TypeContext::new(TargetTypes::default()));
        let loc = Loc::from_raw(10);
        let head = DeclHead::new(ast.tu, name, loc);
        let owner = ast.builder().record(head, TagKind::Struct, None);
        let params = ast.builder().template_param_list(loc, loc, loc, 0, &[], None);
        ast.builder().template_decl(DeclKind::ClassTemplate, owner, params, None);
        let mut out = AssocSet::default();
        let walk = Assoc { ast: &ast, meta: &|| None, mode: Mode::Concrete };
        walk.add_closure_class(Some(owner), &mut out);
        assert!(out.classes.is_empty());
        assert!(
            out.incomplete_reasons().contains(AssocIncompleteReason::UnresolvedDependentMember)
        );
    }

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
        AstBuilder::new(&mut ast).begin_record_definition(rec).unwrap();
        let peer = AstBuilder::new(&mut ast).record(
            DeclHead::new(ns, name("Peer"), Loc::INVALID),
            TagKind::Struct,
            None,
        );
        AstBuilder::new(&mut ast).begin_record_definition(peer).unwrap();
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
        AstBuilder::new(&mut ast).begin_record_definition(rec_b).unwrap();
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
        assert!(s_dep.is_complete());
        assert_eq!(s_dep.incomplete_reasons(), AssocIncompleteReasons::NONE);

        // Concrete mode skips `PackExpansion` completely.
        let mut s_conc = AssocSet::with_bringers();
        add_type_associated_concrete(&ast, pack_rec, &mut s_conc, 0, &|| None);
        assert!(s_conc.namespaces.is_empty());
        assert!(s_conc.classes.is_empty());
        assert!(s_conc.is_complete());

        // Nested `PackExpansion` inside a function type (`void(const Tag&...)`) contributes nothing.
        let fn_pack = ast.types.function(
            BuiltinType::Void.qual_type(),
            &[pack_rec],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let s_fn_pack = associated_entities_with_bringers(&ast, fn_pack);
        assert!(s_fn_pack.namespaces.is_empty() && s_fn_pack.classes.is_empty());
        assert!(s_fn_pack.is_complete());

        // `PackIndexing` computes the intersection across substituted pack elements.
        let dummy_idx = ExprId::new(1);
        let disjoint_args =
            ast.types.arg_list(&[TemplateArg::ty(rec_ty), TemplateArg::ty(rec_b_ty)]);
        let disjoint_pack = ast.types.subst_template_type_parm_pack(tu, 0, disjoint_args);
        let idx_disjoint = ast.types.pack_indexing(disjoint_pack, dummy_idx, None, None);
        let s_disjoint = associated_entities_with_bringers(&ast, idx_disjoint);
        assert!(s_disjoint.namespaces.is_empty() && s_disjoint.classes.is_empty());
        assert!(s_disjoint.is_complete());

        let same_ns_args = ast.types.arg_list(&[TemplateArg::ty(rec_ty), TemplateArg::ty(peer_ty)]);
        let same_ns_pack = ast.types.subst_template_type_parm_pack(tu, 0, same_ns_args);
        let idx_same_ns = ast.types.pack_indexing(same_ns_pack, dummy_idx, None, None);
        let s_same_ns = associated_entities_with_bringers(&ast, idx_same_ns);
        assert_eq!(s_same_ns.namespaces, vec![ns]);
        assert!(s_same_ns.classes.is_empty());
        assert_eq!(s_same_ns.bringers_by_namespace(), vec![vec![ns]]);
        assert!(s_same_ns.is_complete());

        let same_cls_args = ast.types.arg_list(&[TemplateArg::ty(rec_ty), TemplateArg::ty(rec_ty)]);
        let same_cls_pack = ast.types.subst_template_type_parm_pack(tu, 0, same_cls_args);
        let idx_same_cls = ast.types.pack_indexing(same_cls_pack, dummy_idx, None, None);
        let s_same_cls = associated_entities_with_bringers(&ast, idx_same_cls);
        assert_eq!(s_same_cls.namespaces, vec![ns]);
        assert_eq!(s_same_cls.classes, vec![rec]);
        assert_eq!(s_same_cls.bringers_by_namespace(), vec![vec![rec]]);
        assert!(s_same_cls.is_complete());

        // Concrete mode skips `PackIndexing` and `SubstTemplateTypeParmPack`.
        let mut s_idx_conc = AssocSet::with_bringers();
        add_type_associated_concrete(&ast, idx_same_cls, &mut s_idx_conc, 0, &|| None);
        assert!(s_idx_conc.namespaces.is_empty() && s_idx_conc.classes.is_empty());
        assert!(s_idx_conc.is_complete());
        let mut s_subst_conc = AssocSet::with_bringers();
        add_type_associated_concrete(&ast, same_cls_pack, &mut s_subst_conc, 0, &|| None);
        assert!(s_subst_conc.namespaces.is_empty());
        assert!(s_subst_conc.is_complete());

        // Depth bound (`MAX_ASSOC_DEPTH`) stops recursion cleanly inside a top-level `PackExpansion`
        // and records `DepthLimit`.
        let mut deep = rec_ty;
        for _ in 0..MAX_ASSOC_DEPTH {
            deep = ast.types.pointer_to(deep);
        }
        let deep_pack = ast.types.pack_expansion(deep, None);
        let bounded = associated_entities(&ast, deep_pack);
        assert!(bounded.namespaces.is_empty() && bounded.classes.is_empty());
        assert!(bounded.is_incomplete());
        assert_eq!(bounded.incomplete_reasons(), AssocIncompleteReasons::DEPTH_LIMIT);
    }

    #[test]
    fn pack_indexing_propagates_incomplete_unless_exact_empty() {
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
        AstBuilder::new(&mut ast).begin_record_definition(rec).unwrap();
        let rec_ty: QualType = ast.types.record_type(rec).into();
        let mut deep = rec_ty;
        for _ in 0..=MAX_ASSOC_DEPTH {
            deep = ast.types.pointer_to(deep);
        }

        let dummy_idx = ExprId::new(1);
        let trunc_args = ast.types.arg_list(&[TemplateArg::ty(deep), TemplateArg::ty(rec_ty)]);
        let trunc_pack = ast.types.subst_template_type_parm_pack(tu, 0, trunc_args);
        let idx_trunc = ast.types.pack_indexing(trunc_pack, dummy_idx, None, None);
        let s_trunc = associated_entities_with_bringers(&ast, idx_trunc);
        assert!(s_trunc.namespaces.is_empty() && s_trunc.classes.is_empty());
        assert!(s_trunc.is_incomplete());
        assert_eq!(s_trunc.incomplete_reasons(), AssocIncompleteReasons::DEPTH_LIMIT);

        let exact_empty_args = ast
            .types
            .arg_list(&[TemplateArg::ty(deep), TemplateArg::ty(BuiltinType::Int.qual_type())]);
        let exact_empty_pack = ast.types.subst_template_type_parm_pack(tu, 0, exact_empty_args);
        let idx_exact_empty = ast.types.pack_indexing(exact_empty_pack, dummy_idx, None, None);
        let s_exact_empty = associated_entities_with_bringers(&ast, idx_exact_empty);
        assert!(s_exact_empty.namespaces.is_empty());
        assert!(s_exact_empty.is_complete());
    }

    #[test]
    fn incomplete_reasons_bitset_and_invalid_and_missing_meta() {
        let interner = Arc::new(Interner::new());
        let mut ast = Ast::new(Arc::clone(&interner), TypeContext::new(TargetTypes::default()));
        let tu = ast.tu;
        let name = |s: &str| DeclName::ident(interner.intern(s));

        // `AssocIncompleteReasons` bitset operations and iteration order.
        let mut reasons = AssocIncompleteReasons::NONE;
        assert!(reasons.is_empty());
        assert_eq!(reasons.iter().collect::<Vec<_>>(), Vec::new());
        reasons |= AssocIncompleteReasons::MISSING_STD_META;
        reasons.insert(AssocIncompleteReason::DepthLimit);
        assert!(!reasons.is_empty());
        assert!(reasons.contains(AssocIncompleteReason::DepthLimit));
        assert!(reasons.contains(AssocIncompleteReason::MissingStdMeta));
        assert!(!reasons.contains(AssocIncompleteReason::UninstantiatedSpecialization));
        assert!(reasons.contains_all(AssocIncompleteReasons::DEPTH_LIMIT));
        assert_eq!(
            reasons.iter().collect::<Vec<_>>(),
            vec![AssocIncompleteReason::DepthLimit, AssocIncompleteReason::MissingStdMeta]
        );

        // `BuiltinType::Error` marks `InvalidType` in both modes.
        let err_ty = BuiltinType::Error.qual_type();
        let s_dep = associated_entities_with_bringers(&ast, err_ty);
        assert!(s_dep.is_incomplete());
        assert_eq!(s_dep.incomplete_reasons(), AssocIncompleteReasons::INVALID_TYPE);
        let mut s_conc = AssocSet::default();
        add_type_associated_concrete(&ast, err_ty, &mut s_conc, 0, &|| None);
        assert!(s_conc.is_incomplete());
        assert_eq!(s_conc.incomplete_reasons(), AssocIncompleteReasons::INVALID_TYPE);

        // Plain forward-declared non-template record (never defined in the unit)
        // has no bases anywhere in the unit, so its associated set is exact.
        let fwd_ns = AstBuilder::new(&mut ast).namespace(
            DeclHead::new(tu, name("fwd"), Loc::INVALID),
            false,
            None,
        );
        let fwd_rec = AstBuilder::new(&mut ast).record(
            DeclHead::new(fwd_ns, name("Fwd"), Loc::INVALID),
            TagKind::Struct,
            None,
        );
        let fwd_ty: QualType = ast.types.record_type(fwd_rec).into();
        let s_fwd = associated_entities_with_bringers(&ast, fwd_ty);
        assert_eq!(s_fwd.namespaces, vec![fwd_ns]);
        assert_eq!(s_fwd.classes, vec![fwd_rec]);
        assert!(s_fwd.is_complete());
        assert_eq!(s_fwd.incomplete_reasons(), AssocIncompleteReasons::NONE);

        // `MetaInfo` without `std::meta` marks `MissingStdMeta` in both modes.
        let meta_ty = BuiltinType::MetaInfo.qual_type();
        let s_meta_missing = associated_entities_with_bringers(&ast, meta_ty);
        assert!(s_meta_missing.namespaces.is_empty());
        assert!(s_meta_missing.is_incomplete());
        assert_eq!(s_meta_missing.incomplete_reasons(), AssocIncompleteReasons::MISSING_STD_META);

        let mut s_meta_conc = AssocSet::default();
        add_type_associated_concrete(&ast, meta_ty, &mut s_meta_conc, 0, &|| None);
        assert!(s_meta_conc.is_incomplete());
        assert_eq!(s_meta_conc.incomplete_reasons(), AssocIncompleteReasons::MISSING_STD_META);

        // Combined reasons in one function type: deep pointer chain + missing `std::meta` + `Error`.
        let ns = AstBuilder::new(&mut ast).namespace(
            DeclHead::new(tu, name("deep"), Loc::INVALID),
            false,
            None,
        );
        let rec = AstBuilder::new(&mut ast).record(
            DeclHead::new(ns, name("Leaf"), Loc::INVALID),
            TagKind::Struct,
            None,
        );
        let mut deep_ptr: QualType = ast.types.record_type(rec).into();
        for _ in 0..=MAX_ASSOC_DEPTH {
            deep_ptr = ast.types.pointer_to(deep_ptr);
        }
        let combined_fn = ast.types.function(
            BuiltinType::Error.qual_type(),
            &[deep_ptr, meta_ty],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let s_combined = associated_entities_with_bringers(&ast, combined_fn);
        assert!(s_combined.is_incomplete());
        let expected = AssocIncompleteReasons::DEPTH_LIMIT
            | AssocIncompleteReasons::MISSING_STD_META
            | AssocIncompleteReasons::INVALID_TYPE;
        assert_eq!(s_combined.incomplete_reasons(), expected);
        assert_eq!(
            s_combined.incomplete_reasons().iter().collect::<Vec<_>>(),
            vec![
                AssocIncompleteReason::DepthLimit,
                AssocIncompleteReason::MissingStdMeta,
                AssocIncompleteReason::InvalidType,
            ]
        );
    }
}
