//! A friend's written form (spec/ast.md §23; WP-3164, the WP-3124 design).
//!
//! A `Friend` declaration records what it befriends ([`FriendTarget`]).
//! When the friend is written with parts the target cannot hold (a
//! qualified declarator-id, a template-id, a special member name, a
//! function kept with its type only, a qualified class friend with a
//! template-head of its own), the declaration also has one
//! [`FriendForm`] row: the qualifier and the template arguments as
//! written (their expressions included), the friend's own template-heads
//! and trailing requires-clause, and what the written name refers to
//! ([`FriendForm::entity`]). Rows live in [`DeclArena::friend_forms`] in
//! declaration order; `ColdDeclData::friend_form` maps a `Friend` to its
//! row. Sema reads its own friend matching state from the row.

use std::fmt::Write as _;

use kiln_source::{FileId, Loc, SourceManager};

use crate::Ast;
use crate::decl::{ConstexprKind, DeclArena, DeclKind, FriendKind, FriendTarget};
use crate::ids::{ArgListId, DeclId, ExprId, ListId, NnsId, TemplateParamListId};
use crate::names::DeclName;
use crate::slot::AlreadySet;
use crate::written_refs::{WrittenRef, WrittenRefId};

/// The lookup rule used by a friend declaration (spec/ast.md §23.7).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
#[repr(u8)]
pub enum FriendBindingRule {
    /// The innermost namespace, or the innermost non-class scope for a local class.
    InnermostNamespace,
    /// Ordinary lookup for an unqualified template-id or unqualified tagless type.
    Ordinary,
    /// Lookup by a qualified name, including a qualified special member.
    Qualified,
    /// Unqualified lookup selected a member of an enclosing class.
    EnclosingClass,
    /// The compiler supplied the friend without a written name to look up.
    Implicit,
    /// Unqualified class-key friend found in an enclosed namespace.
    InnermostNamespaceSubtree,
}

/// Whether the current friend row can name an entity.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FriendBindingStatus {
    /// The row records a selected entity or a known pattern candidate.
    Bound,
    /// No entity is recorded yet because matching runs at instantiation.
    DeferredToInstantiation,
    /// No entity is recorded and the row does not mark deferred matching.
    Unresolved,
}

/// The semantic binding of a friend, independent of its written form.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub struct FriendBinding {
    /// The lookup rule used by the friend declaration.
    pub rule: FriendBindingRule,
    /// The first declaration of the selected entity, or a known candidate
    /// in a dependent pattern. A resolved function template-id names its
    /// specialization. [`Ast::spec_info`] gives its primary template.
    pub bound: Option<DeclId>,
    /// The using-declaration owning the shadow through which lookup found the entity.
    pub via: Option<DeclId>,
    /// Whether this innermost-scope declaration introduced a new entity.
    pub introduces: bool,
    /// An entity is absent because the friend is matched at instantiation.
    pub deferred_to_instantiation: bool,
}

impl FriendBinding {
    /// Distinguishes a deferred friend from an unresolved one even when
    /// no [`FriendForm`] describes its written spelling.
    pub const fn status(self) -> FriendBindingStatus {
        if self.bound.is_some() {
            FriendBindingStatus::Bound
        } else if self.deferred_to_instantiation {
            FriendBindingStatus::DeferredToInstantiation
        } else {
            FriendBindingStatus::Unresolved
        }
    }
}

/// The entity a friend declaration declares, by its identity
/// ([`Ast::friend_entity`], spec/ast.md §4.4 "Friend declarations";
/// WP-5134).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FriendEntity {
    /// The friend redeclares (or, qualified, names) an entity declared
    /// before it: the entity's first declaration, which keys it.
    Redeclares(DeclId),
    /// The friend is the first declaration of a new entity, which ordinary
    /// lookup does not find until a declaration outside the class
    /// declares it ([namespace.memdef]/3): the friend's own declaration
    /// (a template, for a friend template).
    NewFriendOnly(DeclId),
    /// The friend's target depends on the enclosing template's
    /// parameters, so it names an entity only in each specialization of
    /// that template, whose instantiated friend answers `Redeclares`
    /// ([temp.friend]/1): a qualified friend with a dependent qualifier
    /// (`friend void W<T>::f();`), a dependent function template
    /// specialization (`friend void h<>(T);`) or a dependent special
    /// member (`friend Z<T>::Z();`). It holds the candidate the pattern's
    /// lookup found (its first declaration), when there is one.
    NamedPerSpecialization(Option<DeclId>),
    /// The friend names a type and declares nothing (`friend T;`, a
    /// qualified `friend class ns::C;`, or a class an earlier declaration
    /// declared).
    Type,
}

#[expect(clippy::disallowed_methods, reason = "position: friend-forms dump output")]
fn friend_dump_loc(sm: &SourceManager, main: Option<FileId>, loc: Loc) -> String {
    match sm.line_col(sm.spelling_loc(loc)) {
        Some(lc) if Some(lc.file) == main => format!("{}:{}", lc.line, lc.col),
        Some(lc) => {
            let name = sm.file_name(lc.file);
            let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
            format!("{base}:{}:{}", lc.line, lc.col)
        }
        None => "?".to_string(),
    }
}

impl Ast {
    /// Returns the binding recorded for `d`, a `Friend` declaration.
    ///
    /// # Panics
    /// If `d` is not a friend declaration.
    pub fn friend_binding(&self, d: DeclId) -> FriendBinding {
        assert_eq!(self.decls.get(d).kind(), DeclKind::Friend);
        *self.decls.cold.friend_bindings.get(d).expect("a friend has a binding")
    }

    /// Recorded friend declarations and their semantic bindings, in unspecified order.
    pub fn friend_bindings(&self) -> impl Iterator<Item = (DeclId, FriendBinding)> + '_ {
        self.decls.cold.friend_bindings.iter().map(|(d, &binding)| (d, binding))
    }

    /// The entity `fd`, a `Friend` declaration, declares (WP-5134): the
    /// entity it redeclares, keyed by [`Ast::first`] (a friend of a
    /// templated class's pattern included, [`Ast::link_pattern_friend`]),
    /// a new entity it is the first declaration of, the candidate of a
    /// friend matched per specialization of its templated class, or a
    /// type. A friend function definition in a templated class keeps a
    /// first declaration of its own (it defines the function only where
    /// it is instantiated); its binding names the entity it redeclares.
    ///
    /// # Panics
    /// If `fd` is not a friend declaration.
    pub fn friend_entity(&self, fd: DeclId) -> FriendEntity {
        // A template stands for its pattern, as for `first`.
        let entity = |d: DeclId| {
            let first = self.entity_key(d);
            self.described_template(first).unwrap_or(first)
        };
        let binding = self.friend_binding(fd);
        let t = match self.decls.friend_target(fd) {
            FriendTarget::Decl(t) | FriendTarget::Type { owned_tag: Some(t), .. } => t,
            // A function kept with its type only: a function template
            // specialization, resolved now (to the specialization, as in a
            // non-template class) unless it is dependent, or a dependent
            // special member (spec/ast.md §23).
            FriendTarget::Type { ty, owned_tag: None } if self.types.is_function(ty) => {
                return match binding.bound {
                    Some(b) if self.spec_info(b).is_some() => FriendEntity::Redeclares(entity(b)),
                    b => FriendEntity::NamedPerSpecialization(b.map(entity)),
                };
            }
            FriendTarget::Type { owned_tag: None, .. } => return FriendEntity::Type,
        };
        let own = entity(t);
        // A qualified friend names a declaration outside its class.
        if own != self.described_template(t).unwrap_or(t)
            || self.decls.lexical_ctx(t) != self.decls.lexical_ctx(fd)
        {
            return FriendEntity::Redeclares(own);
        }
        // A qualified friend whose qualifier is dependent: sema declares
        // it in the class and matches it per specialization.
        if binding.rule == FriendBindingRule::Qualified {
            return FriendEntity::NamedPerSpecialization(binding.bound.map(entity));
        }
        // An unqualified non-template friend function whose type depends on
        // the enclosing template's parameters (`friend int g(T);`): each
        // specialization declares or redeclares its own function
        // ([temp.friend]/1, [temp.friend]/4; WP-5193).
        if self.decls.get(t).kind().is_function()
            && self.decls.get(t).ty().is_some_and(|ty| self.types.is_dependent(ty))
        {
            return FriendEntity::NamedPerSpecialization(binding.bound.map(entity));
        }
        match binding.bound.map(entity) {
            Some(b) if b != own => FriendEntity::Redeclares(b),
            _ => FriendEntity::NewFriendOnly(own),
        }
    }

    /// One line per friend binding, in declaration order.
    pub fn dump_friend_bindings(&self, sm: &SourceManager, main: Option<FileId>) -> String {
        // Keep the inline namespace when naming the declaration selected by lookup.
        let names =
            crate::dump::AstNames::for_debug_info_at(self, Some(sm), &[]).with_basename_locations();
        let mut out = String::new();
        for fd in self.decls.ids().filter(|&d| self.decls.get(d).kind() == DeclKind::Friend) {
            let b = self.friend_binding(fd);
            let at = friend_dump_loc(sm, main, self.decls.get(fd).loc());
            let _ = write!(out, "{at} FriendBinding {:?} bound=", b.rule);
            if let Some(d) = b.bound {
                crate::types::TypeNames::write_decl_name(&names, d, true, &mut out);
                let spec = self.spec_info(d).map(|(_, spec)| spec);
                if let Some(spec) = spec {
                    crate::types::write_arg_list_scoped_of(
                        &self.types,
                        &names,
                        d,
                        spec.print_args,
                        &mut out,
                    );
                }
                let _ = write!(out, "@{}", friend_dump_loc(sm, main, self.decls.get(d).loc()));
                if self.decls.get(d).kind().is_function()
                    && let Some(spec) = spec
                {
                    let template = self.first(spec.template);
                    out.push_str(" template=");
                    crate::types::TypeNames::write_decl_name(&names, template, true, &mut out);
                    let _ = write!(
                        out,
                        "@{}",
                        friend_dump_loc(sm, main, self.decls.get(template).loc())
                    );
                }
            } else {
                out.push_str("none");
            }
            if let Some(via) = b.via {
                out.push_str(" via=");
                crate::types::TypeNames::write_decl_name(&names, via, true, &mut out);
                let _ = write!(out, "@{}", friend_dump_loc(sm, main, self.decls.get(via).loc()));
            }
            if b.status() == FriendBindingStatus::DeferredToInstantiation {
                out.push_str(" status=deferred-to-instantiation");
            }
            let _ = writeln!(out, " introduces={}", b.introduces);
        }
        out
    }
}

/// What kind of friend a row describes (spec/ast.md §23.2).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
#[repr(u8)]
pub enum FriendFormKind {
    /// A function or function template with a qualified name, written
    /// decl-specifiers, or a dependent function lookup.
    Function,
    /// A function template specialization ([temp.friend]/1.3:
    /// `friend void h<int>();`, `friend void f<>(T);`).
    Specialization,
    /// A constructor (`friend Z<T>::Z();`).
    Constructor,
    /// A destructor (`friend Z<T>::~Z();`).
    Destructor,
    /// A conversion function (`friend Z<T>::operator int();`).
    Conversion,
    /// A class with a template-head of its own
    /// (`template <class U> friend class A<U>::In;`); its written
    /// qualifier is the type sugar of the target.
    Class,
}

impl FriendFormKind {
    /// The dump's spelling.
    pub const fn spelling(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Specialization => "specialization",
            Self::Constructor => "constructor",
            Self::Destructor => "destructor",
            Self::Conversion => "conversion",
            Self::Class => "class",
        }
    }
}

/// The flags of a [`FriendForm`] (spec/ast.md §23.2).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, kiln_snap::Snap)]
pub struct FriendFormFlags(u8);

impl FriendFormFlags {
    /// No flag.
    pub const NONE: Self = Self(0);
    /// The qualifier begins with the global `::` (`friend void ::N::k();`).
    pub const GLOBAL: Self = Self(1);
    /// The template-id after the qualifier is introduced by `template`
    /// (`friend void Bq<8>::template t<1>();`).
    pub const TEMPLATE_KW: Self = Self(2);
    /// A friend of every specialization ([temp.friend]/5): the friend's
    /// own template-head deduces the qualifier's template arguments
    /// (`template <class U> friend void A<U>::f();`).
    pub const EVERY_SPEC: Self = Self(4);
    /// The friend is matched per specialization of its class: its
    /// qualifier, template arguments, own template-head or type depend on
    /// the class's template parameters. [`FriendForm::entity`] is then a
    /// candidate, not the referent.
    pub const DEPENDENT: Self = Self(8);
    /// The friend was accepted with clang's `-Wunsupported-friend`
    /// warning (a dependent nested name specifier for a friend).
    pub const UNSUPPORTED: Self = Self(16);
    /// The definition lookup set of this dependent function friend is
    /// complete, including when it is empty.
    pub const FOUND_COMPLETE: Self = Self(32);

    /// The raw bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether every flag of `other` is set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for FriendFormFlags {
    type Output = Self;
    fn bitor(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
}

impl std::ops::BitOrAssign for FriendFormFlags {
    fn bitor_assign(&mut self, o: Self) {
        self.0 |= o.0;
    }
}

/// Function-relevant decl-specifiers written on a friend declaration
/// (spec/ast.md §23.2; WP-3732).
///
/// Only valid function-friend specifiers (`constexpr`, `consteval`, `inline`)
/// are recorded: storage-class specifiers (`static`, `extern`, `mutable`,
/// `register`, `typedef`, `thread_local`) and `virtual`/`explicit` are
/// ill-formed on friends and diagnosed/dropped by the parser; `constinit` is
/// ill-formed on functions and diagnosed by sema; class friends
/// ([`FriendFormKind::Class`]) have none (`NONE`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, kiln_snap::Snap)]
pub struct FriendDeclSpecBits(u8);

impl FriendDeclSpecBits {
    /// No specifier written.
    pub const NONE: Self = Self(0);
    /// `constexpr` written.
    pub const CONSTEXPR: Self = Self(1);
    /// `consteval` written.
    pub const CONSTEVAL: Self = Self(2);
    /// `inline` written.
    pub const INLINE: Self = Self(4);
    /// All valid bits.
    pub const ALL: Self = Self(Self::CONSTEXPR.0 | Self::CONSTEVAL.0 | Self::INLINE.0);

    /// The raw bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Reconstructs from raw bits, masking unknown bits.
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Whether no specifier is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every bit of `other` is set.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The `constexpr` / `consteval` kind encoded by these specifiers.
    pub const fn constexpr_kind(self) -> ConstexprKind {
        if self.contains(Self::CONSTEVAL) {
            ConstexprKind::Consteval
        } else if self.contains(Self::CONSTEXPR) {
            ConstexprKind::Constexpr
        } else {
            ConstexprKind::None
        }
    }
}

impl std::ops::BitOr for FriendDeclSpecBits {
    type Output = Self;
    fn bitor(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
}

impl std::ops::BitOrAssign for FriendDeclSpecBits {
    fn bitor_assign(&mut self, o: Self) {
        self.0 |= o.0;
    }
}

/// Token locations for the specifiers recorded in [`FriendForm::specs`]
/// (stored in `ColdDeclData::friend_spec_locs` only when `specs` is
/// non-empty; spec/ast.md §23.2; WP-3732).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct FriendDeclSpecLocs {
    /// Location of the `constexpr` token, or [`Loc::INVALID`] if absent.
    pub constexpr_loc: Loc,
    /// Location of the `consteval` token, or [`Loc::INVALID`] if absent.
    pub consteval_loc: Loc,
    /// Location of the `inline` token, or [`Loc::INVALID`] if absent.
    pub inline_loc: Loc,
}

impl Default for FriendDeclSpecLocs {
    fn default() -> Self {
        Self::NONE
    }
}

impl FriendDeclSpecLocs {
    /// No specifier locations.
    pub const NONE: Self =
        Self { constexpr_loc: Loc::INVALID, consteval_loc: Loc::INVALID, inline_loc: Loc::INVALID };
}

/// One friend's written form (40 bytes, a `size_of` test; spec/ast.md
/// §23.2).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub struct FriendForm {
    /// What kind of friend.
    pub kind: FriendFormKind,
    /// [`FriendFormFlags`].
    pub flags: FriendFormFlags,
    /// Function-relevant decl-specifiers written on the friend declaration
    /// ([`FriendDeclSpecBits`]; token locations live in
    /// `ColdDeclData::friend_spec_locs` when non-empty).
    pub specs: FriendDeclSpecBits,
    /// The befriended name as written (`g`, `h`, `~Z`, `operator int`;
    /// a constructor's and destructor's name is the qualifier's class's,
    /// a class friend's its identifier).
    pub name: DeclName,
    /// Where the name was written.
    pub name_loc: Loc,
    /// The nested-name-specifier as written: a `Nns::Type` component
    /// keeps its sugar, so `Bq<sizeof(sizeof(f(T())))>::` holds the
    /// expression, not the converted `8`. None when unqualified.
    pub qualifier: Option<NnsId>,
    /// Where the qualifier begins (invalid when unqualified).
    pub qualifier_loc: Loc,
    /// The template-id's arguments as written: `Some(ArgListId::EMPTY)`
    /// for `f<>`, None for no template-id.
    pub args: Option<ArgListId>,
    /// What the written name refers to (spec/ast.md §23.3): None when the
    /// target is a declaration that is the entity, or when nothing is
    /// known; with [`FriendFormFlags::DEPENDENT`] a candidate.
    pub entity: Option<DeclId>,
    /// The first declarations from lookup of the written name: function
    /// templates for a specialization, functions and function templates
    /// for a dependent function friend (§23.3). For dependent function
    /// friends, test `FOUND_COMPLETE` before treating this as exhaustive.
    pub found: ListId,
    /// The friend's own template-heads, outermost first
    /// (`TemplateParamListId`s; the inner one of `template <class T>
    /// template <class U> friend void A<T>::g(U);` second).
    pub heads: ListId,
    /// The trailing requires-clause.
    pub requires: Option<ExprId>,
}

impl FriendForm {
    /// A row of `kind` for the name `name` written at `name_loc`, with no
    /// other part.
    pub const fn new(kind: FriendFormKind, name: DeclName, name_loc: Loc) -> Self {
        Self {
            kind,
            flags: FriendFormFlags::NONE,
            specs: FriendDeclSpecBits::NONE,
            name,
            name_loc,
            qualifier: None,
            qualifier_loc: Loc::INVALID,
            args: None,
            entity: None,
            found: ListId::EMPTY,
            heads: ListId::EMPTY,
            requires: None,
        }
    }
}

/// [`Ast::friend_form`]: a `Friend`'s written form, absent, or not known.
#[derive(Clone, Copy, Debug)]
pub enum FriendFormAnswer<'a> {
    /// The row.
    Row(FriendFormView<'a>),
    /// The friend has no written parts beyond its target (unqualified, no
    /// template-id: `friend void f(int);`, `friend class C;`).
    None,
    /// The declaration was read from a module image, which does not carry
    /// rows (phase 1): whether it had one is not known.
    NotCarried,
}

impl<'a> FriendFormAnswer<'a> {
    /// The row, if any.
    pub fn row(self) -> Option<FriendFormView<'a>> {
        match self {
            Self::Row(v) => Some(v),
            Self::None | Self::NotCarried => None,
        }
    }
}

/// A borrowed row with the `Ast` it belongs to.
#[derive(Clone, Copy, Debug)]
pub struct FriendFormView<'a> {
    ast: &'a Ast,
    friend: DeclId,
    row: &'a FriendForm,
}

impl<'a> FriendFormView<'a> {
    /// The `Friend` declaration.
    pub fn friend_decl(self) -> DeclId {
        self.friend
    }

    /// The row's fields.
    pub fn form(self) -> &'a FriendForm {
        self.row
    }

    /// [`FriendForm::kind`].
    pub fn kind(self) -> FriendFormKind {
        self.row.kind
    }

    /// [`FriendForm::flags`].
    pub fn flags(self) -> FriendFormFlags {
        self.row.flags
    }

    /// Whether flag `f` is set.
    pub fn has(self, f: FriendFormFlags) -> bool {
        self.row.flags.contains(f)
    }

    /// [`FriendForm::specs`].
    pub fn decl_specs(self) -> FriendDeclSpecBits {
        self.row.specs
    }

    /// The `constexpr` / `consteval` kind written on this friend.
    pub fn constexpr_kind(self) -> ConstexprKind {
        self.row.specs.constexpr_kind()
    }

    /// Whether `constexpr` was written on this friend.
    pub fn is_constexpr(self) -> bool {
        self.row.specs.contains(FriendDeclSpecBits::CONSTEXPR)
    }

    /// Whether `consteval` was written on this friend.
    pub fn is_consteval(self) -> bool {
        self.row.specs.contains(FriendDeclSpecBits::CONSTEVAL)
    }

    /// Whether `inline` was written on this friend.
    pub fn is_inline(self) -> bool {
        self.row.specs.contains(FriendDeclSpecBits::INLINE)
    }

    /// The written specifier token locations, if any specifier was written.
    pub fn spec_locs(self) -> Option<FriendDeclSpecLocs> {
        self.ast.decls.friend_spec_locs(self.friend)
    }

    /// The `constexpr` token location, if `constexpr` was written.
    pub fn constexpr_loc(self) -> Option<Loc> {
        self.is_constexpr()
            .then(|| self.spec_locs().map(|l| l.constexpr_loc))
            .flatten()
            .filter(|l| l.is_valid())
    }

    /// The `consteval` token location, if `consteval` was written.
    pub fn consteval_loc(self) -> Option<Loc> {
        self.is_consteval()
            .then(|| self.spec_locs().map(|l| l.consteval_loc))
            .flatten()
            .filter(|l| l.is_valid())
    }

    /// The `inline` token location, if `inline` was written.
    pub fn inline_loc(self) -> Option<Loc> {
        self.is_inline()
            .then(|| self.spec_locs().map(|l| l.inline_loc))
            .flatten()
            .filter(|l| l.is_valid())
    }

    /// [`FriendForm::name`].
    pub fn name(self) -> DeclName {
        self.row.name
    }

    /// [`FriendForm::name_loc`].
    pub fn name_loc(self) -> Loc {
        self.row.name_loc
    }

    /// [`FriendForm::qualifier`].
    pub fn qualifier(self) -> Option<NnsId> {
        self.row.qualifier
    }

    /// [`FriendForm::qualifier_loc`].
    pub fn qualifier_loc(self) -> Loc {
        self.row.qualifier_loc
    }

    /// [`FriendForm::args`].
    pub fn args(self) -> Option<ArgListId> {
        self.row.args
    }

    /// What the written name refers to: the row's entity, else (not
    /// `DEPENDENT`) the target when it is a declaration.
    pub fn entity(self) -> Option<DeclId> {
        if self.row.entity.is_some() || self.has(FriendFormFlags::DEPENDENT) {
            return self.row.entity;
        }
        match self.ast.decls.friend_target(self.friend) {
            FriendTarget::Decl(t) => Some(t),
            FriendTarget::Type { .. } => None,
        }
    }

    /// [`FriendForm::found`].
    pub fn found(self) -> impl ExactSizeIterator<Item = DeclId> + 'a {
        self.ast.lists.iter::<DeclId>(self.row.found)
    }

    /// Whether a dependent function friend's `found` is complete.
    /// This is false when the lookup or some of its entries are unavailable.
    pub fn found_complete(self) -> bool {
        self.has(FriendFormFlags::FOUND_COMPLETE)
    }

    /// [`FriendForm::heads`], outermost first.
    pub fn heads(self) -> impl ExactSizeIterator<Item = TemplateParamListId> + 'a {
        self.ast.lists.iter::<TemplateParamListId>(self.row.heads)
    }

    /// The outermost own head.
    pub fn head(self) -> Option<TemplateParamListId> {
        self.ast.lists.at::<TemplateParamListId>(self.row.heads, 0)
    }

    /// The parameters of head `h` as declarations (their defaults and
    /// type-constraints are theirs; `TemplateTables`).
    pub fn head_params(self, h: TemplateParamListId) -> impl ExactSizeIterator<Item = DeclId> + 'a {
        let l = self.ast.templates.param_list(h).params;
        self.ast.lists.iter::<DeclId>(l)
    }

    /// The requires-clause of head `h`.
    pub fn head_requires(self, h: TemplateParamListId) -> Option<ExprId> {
        self.ast.templates.param_list(h).requires
    }

    /// [`FriendForm::requires`].
    pub fn requires(self) -> Option<ExprId> {
        self.row.requires
    }
}

/// [`ColdDeclData::friend_form`](crate::decl::ColdDeclData::friend_form)'s
/// value for a `Friend` read from a module image (spec/ast.md §23.4).
pub const NOT_CARRIED: u32 = u32::MAX;

impl DeclArena {
    /// The row of `Friend` `fd`: its index, `Some(NOT_CARRIED)`, or none.
    pub fn friend_form_index(&self, fd: DeclId) -> Option<u32> {
        self.cold.friend_form.get(fd).copied()
    }

    /// The row of `Friend` `fd`, when it has one.
    pub fn friend_form_row(&self, fd: DeclId) -> Option<&FriendForm> {
        let i = self.friend_form_index(fd).filter(|&i| i != NOT_CARRIED)?;
        self.friend_forms.get(i as usize)
    }

    /// Every row with its `Friend`, in declaration order.
    pub fn friend_forms(&self) -> impl ExactSizeIterator<Item = (DeclId, &FriendForm)> + '_ {
        self.friend_form_decls.iter().copied().zip(self.friend_forms.iter())
    }

    /// Records the row of `Friend` `fd` (write-once).
    ///
    /// # Errors
    /// When `fd` has a row, or is marked not carried, already.
    ///
    /// # Panics
    /// If `fd` is not a `Friend`, or more than `u32::MAX - 1` rows.
    pub fn set_friend_form(&mut self, fd: DeclId, row: FriendForm) -> Result<(), AlreadySet> {
        assert_eq!(self.get(fd).kind(), DeclKind::Friend, "a friend form of a non-friend");
        let i = u32::try_from(self.friend_forms.len()).expect("friend form rows");
        assert!(i != NOT_CARRIED, "friend form rows");
        self.cold.friend_form.insert(fd, i)?;
        self.friend_forms.push(row);
        self.friend_form_decls.push(fd);
        Ok(())
    }

    /// Adds flags `f` to the row of `fd` (monotone), when it has one.
    pub fn add_friend_form_flags(&mut self, fd: DeclId, f: FriendFormFlags) {
        if let Some(i) = self.friend_form_index(fd).filter(|&i| i != NOT_CARRIED)
            && let Some(r) = self.friend_forms.get_mut(i as usize)
        {
            r.flags |= f;
        }
    }

    /// Sets the entity of the row of `fd` when it has none (a
    /// [temp.friend]/5 friend's, found once it is registered).
    pub fn set_friend_form_entity(&mut self, fd: DeclId, e: Option<DeclId>) {
        if let Some(i) = self.friend_form_index(fd).filter(|&i| i != NOT_CARRIED)
            && let Some(r) = self.friend_forms.get_mut(i as usize)
            && r.entity.is_none()
        {
            r.entity = e;
        }
    }

    /// Restores a carried function row's trailing requires-clause once its
    /// declaration image has rebuilt the expressions (spec/ast.md §23.5).
    pub fn set_friend_form_requires(&mut self, fd: DeclId, requires: ExprId) {
        if let Some(i) = self.friend_form_index(fd).filter(|&i| i != NOT_CARRIED)
            && let Some(row) = self.friend_forms.get_mut(i as usize)
        {
            row.requires = Some(requires);
        }
    }

    /// Marks `Friend` `fd`, read from a module image, as one whose row is
    /// not carried ([`FriendFormAnswer::NotCarried`]).
    pub fn set_friend_form_not_carried(&mut self, fd: DeclId) {
        let _ = self.cold.friend_form.insert(fd, NOT_CARRIED);
    }

    /// The written decl-specifier token locations of `Friend` `fd`, when any
    /// specifier was recorded on its [`FriendForm`] (spec/ast.md §23.2).
    pub fn friend_spec_locs(&self, fd: DeclId) -> Option<FriendDeclSpecLocs> {
        self.cold.friend_spec_locs.get(fd).copied()
    }

    /// Records the written decl-specifier token locations of `Friend` `fd`
    /// (write-once; spec/ast.md §23.2).
    ///
    /// # Errors
    /// When `fd` already has specifier locations recorded.
    pub fn set_friend_spec_locs(
        &mut self,
        fd: DeclId,
        locs: FriendDeclSpecLocs,
    ) -> Result<(), AlreadySet> {
        self.cold.friend_spec_locs.insert(fd, locs)
    }
}

/// The written references of one template-head of a friend declaration
/// (spec/ast.md §23.4, §18; WP-3782).
#[derive(Clone, Copy, Debug)]
pub struct FriendHeadRefSlice<'a> {
    ast: &'a Ast,
    head: TemplateParamListId,
    start: u32,
    len: u32,
}

impl<'a> FriendHeadRefSlice<'a> {
    /// The template parameter list this slice belongs to.
    pub fn head(self) -> TemplateParamListId {
        self.head
    }

    /// The half-open index range into [`Ast::written_refs`] (empty when
    /// recording was off or the head contains no written names).
    pub fn range(self) -> std::ops::Range<usize> {
        let lo = self.start as usize;
        lo..lo + self.len as usize
    }

    /// Number of written references in this head.
    pub fn len(self) -> usize {
        self.len as usize
    }

    /// Whether this head has no written references.
    pub fn is_empty(self) -> bool {
        self.len == 0
    }

    /// The written reference rows in this head, in recording order.
    pub fn refs(self) -> &'a [WrittenRef] {
        self.ast.written_refs.slice(self.range())
    }

    /// The `(WrittenRefId, &WrittenRef)` pairs in this head, in recording
    /// order.
    pub fn iter(self) -> impl ExactSizeIterator<Item = (WrittenRefId, &'a WrittenRef)> + 'a {
        let lo = self.start as usize;
        self.refs()
            .iter()
            .enumerate()
            .map(move |(offset, r)| (WrittenRefId::from_index(lo + offset), r))
    }
}

/// The written references of a friend declaration's own template-heads,
/// outermost head first, with a per-head split (spec/ast.md §23.4, §18;
/// WP-3782).
#[derive(Clone, Debug)]
pub struct FriendHeadRefs<'a> {
    ast: &'a Ast,
    heads: Vec<(TemplateParamListId, u32, u32)>,
}

impl<'a> FriendHeadRefs<'a> {
    /// Per-head slices, outermost head first, one entry per own head of the
    /// friend declaration (matching `FriendForm::heads` when present).
    pub fn heads(&self) -> impl ExactSizeIterator<Item = FriendHeadRefSlice<'a>> + '_ {
        self.heads.iter().map(|&(head, start, len)| FriendHeadRefSlice {
            ast: self.ast,
            head,
            start,
            len,
        })
    }

    /// Number of own template-heads on this friend declaration.
    pub fn head_count(&self) -> usize {
        self.heads.len()
    }

    /// The `i`-th head's slice (0 is outermost), if present.
    pub fn head(&self, i: usize) -> Option<FriendHeadRefSlice<'a>> {
        self.heads.get(i).map(|&(head, start, len)| FriendHeadRefSlice {
            ast: self.ast,
            head,
            start,
            len,
        })
    }

    /// All written references across every own head, outermost head first,
    /// in recording order.
    pub fn iter(&self) -> impl Iterator<Item = (WrittenRefId, &'a WrittenRef)> + '_ {
        self.heads().flat_map(FriendHeadRefSlice::iter)
    }

    /// Total number of written references across all own heads.
    pub fn len(&self) -> usize {
        self.heads.iter().map(|&(_, _, len)| len as usize).sum()
    }

    /// Whether there are no written references across all own heads.
    pub fn is_empty(&self) -> bool {
        self.heads.iter().all(|&(_, _, len)| len == 0)
    }
}

impl Ast {
    /// The written form of `Friend` `fd` (spec/ast.md §23).
    pub fn friend_form(&self, fd: DeclId) -> FriendFormAnswer<'_> {
        match self.decls.friend_form_index(fd) {
            None => FriendFormAnswer::None,
            Some(NOT_CARRIED) => FriendFormAnswer::NotCarried,
            Some(i) => match self.decls.friend_forms.get(i as usize) {
                Some(row) => FriendFormAnswer::Row(FriendFormView { ast: self, friend: fd, row }),
                None => FriendFormAnswer::None,
            },
        }
    }

    /// The own template-heads of `Friend` declaration `fd`, outermost head
    /// first (spec/ast.md §23.4; WP-3782): `FriendForm::heads` when the row
    /// has any, else the head of a friend-declared `ClassTemplate` or
    /// `FunctionTemplate` target (`FriendTarget::Decl(t)` whose pattern has
    /// `FriendKind != None`). Empty for non-friends and non-template friends.
    pub fn friend_own_heads(&self, fd: DeclId) -> Vec<TemplateParamListId> {
        if self.decls.get(fd).kind() != DeclKind::Friend {
            return Vec::new();
        }
        if let Some(row) = self.decls.friend_form_row(fd)
            && !self.lists.is_empty(row.heads)
        {
            return self.lists.iter::<TemplateParamListId>(row.heads).collect();
        }
        if let FriendTarget::Decl(t) = self.decls.friend_target(fd)
            && let Some(info) = self.template_info(t)
            && matches!(
                self.decls.get(t).kind(),
                DeclKind::ClassTemplate | DeclKind::FunctionTemplate
            )
            && info.pattern.is_some_and(|p| self.decls.get(p).misc().friend() != FriendKind::None)
        {
            return vec![info.params];
        }
        Vec::new()
    }

    /// The written references in `Friend` declaration `fd`'s own
    /// template-heads, outermost head first, with a per-head split
    /// (spec/ast.md §23.4, §18; WP-3782). Computed from the AST's recorded
    /// per-head ranges, never from location spans.
    pub fn friend_head_refs(&self, fd: DeclId) -> FriendHeadRefs<'_> {
        let heads = self
            .friend_own_heads(fd)
            .into_iter()
            .map(|h| {
                let (start, len) = self.written_refs.friend_head_range(h).unwrap_or((0, 0));
                (h, start, len)
            })
            .collect();
        FriendHeadRefs { ast: self, heads }
    }

    /// The `-fkiln-dump-friend-forms` dump (spec/ast.md §23.5): one line
    /// per row, in declaration order.
    pub fn dump_friend_forms(&self, sm: &SourceManager, main: Option<FileId>) -> String {
        let names = crate::dump::AstNames::new(self);
        let pos = |loc| friend_dump_loc(sm, main, loc);
        let decl = |d: DeclId, out: &mut String| {
            let mut s = String::new();
            crate::types::TypeNames::write_decl_name(&names, d, true, &mut s);
            if s.is_empty() {
                s.push_str("(anonymous)");
            }
            let _ = write!(out, "{s}@{}", pos(self.decls.get(d).loc()));
        };
        let mut out = String::new();
        for (fd, r) in self.decls.friend_forms() {
            let _ =
                write!(out, "{} FriendForm {}", pos(self.decls.get(fd).loc()), r.kind.spelling());
            if !r.specs.is_empty() {
                let locs = self.decls.friend_spec_locs(fd).unwrap_or(FriendDeclSpecLocs::NONE);
                for (bit, kw, loc) in [
                    (FriendDeclSpecBits::CONSTEXPR, "constexpr", locs.constexpr_loc),
                    (FriendDeclSpecBits::CONSTEVAL, "consteval", locs.consteval_loc),
                    (FriendDeclSpecBits::INLINE, "inline", locs.inline_loc),
                ] {
                    if r.specs.contains(bit) {
                        let _ = write!(out, " {kw}@{}", pos(loc));
                    }
                }
            }
            if let Some(q) = r.qualifier {
                let mut s = String::new();
                crate::types::write_nns(&self.types, &names, q, &mut s);
                let _ = write!(out, " qualifier '{s}'");
            }
            let mut n = String::new();
            names.write_decl_name_value(r.name, &mut n);
            let _ = write!(out, " name '{n}'@{}", pos(r.name_loc));
            if let Some(a) = r.args {
                let mut s = String::new();
                crate::types::write_arg_list(&self.types, &names, a, &mut s);
                if s.is_empty() {
                    s.push_str("<>");
                }
                let _ = write!(out, " args {s}");
            }
            let heads = self.lists.len(r.heads);
            if heads > 0 {
                let _ = write!(out, " heads {heads}");
            }
            if r.requires.is_some() {
                out.push_str(" requires");
            }
            if let Some(e) = r.entity {
                out.push_str(" entity ");
                decl(e, &mut out);
            }
            if !self.lists.is_empty(r.found) {
                out.push_str(" found [");
                for (k, f) in self.lists.iter::<DeclId>(r.found).enumerate() {
                    if k > 0 {
                        out.push_str(", ");
                    }
                    decl(f, &mut out);
                }
                out.push(']');
            }
            for (f, s) in [
                (FriendFormFlags::GLOBAL, "global"),
                (FriendFormFlags::TEMPLATE_KW, "template"),
                (FriendFormFlags::EVERY_SPEC, "every-spec"),
                (FriendFormFlags::DEPENDENT, "dependent"),
                (FriendFormFlags::UNSUPPORTED, "unsupported"),
                (FriendFormFlags::FOUND_COMPLETE, "found-complete"),
            ] {
                if r.flags.contains(f) {
                    out.push(' ');
                    out.push_str(s);
                }
            }
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_is_40_bytes() {
        assert_eq!(size_of::<FriendForm>(), 40);
    }

    #[test]
    fn binding_is_12_bytes() {
        assert_eq!(size_of::<FriendBinding>(), 12);
    }
}
