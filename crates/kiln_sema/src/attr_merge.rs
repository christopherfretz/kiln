//! The attributes an implicit specialization of a class or variable
//! template takes from its pattern when the pattern has more than one
//! declaration (spec/sema-templates.md "Attributes of a specialization";
//! WP-5800).
//!
//! A specialization has one declaration of its own, so what the chain of
//! the pattern's declarations says must be on it: `template<class T>
//! struct __attribute__((packed)) S; template<class T> struct S { ... };`
//! is `packed` in every `S<X>`.
//!
//! * A class (a class template, a member class, a member class template)
//!   is instantiated from its definition, which has what clang
//!   `mergeDeclAttributes` left on it: declaration by declaration, an
//!   attribute of the older one is inherited when the newer one has none of
//!   its kind, and the alignment attributes by `mergeAlignedAttrs`
//!   (`Sema::inherited_aligned_of_chain`). A partial or explicit
//!   specialization's declarations are not merged
//!   (`Ast::class_keeps_own_attrs`). Declarations after the definition
//!   have no part in it, but for a friend's `packed` and `aligned`, which
//!   go onto the definition (`Sema::friend_layout_counts_after_def`).
//! * A variable is instantiated from its pattern's first declaration
//!   alone, a member variable template also from its out-of-line
//!   definition (`Ast::var_spec_attr_decls`).
//!   Its alignment also counts the definition's `alignas` ([dcl.align]) and
//!   a partial specialization's every alignment attribute (g++), which
//!   clang ignores (`Sema::later_var_alignments`).

use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
use kiln_ast::decl::FriendKind;
use kiln_ast::ids::{ExprId, ListId, RawId};
use kiln_ast::templates::SpecKind;
use kiln_ast::{AttrId, DeclId};
use kiln_diag::DiagId;

use crate::Sema;
use crate::after_def::attr_class;
use crate::templ::args::MultiLevelArgs;
use crate::templ::subst::Substituter;

/// Whether a class declaration's attribute of kind `k` can be inherited
/// from an earlier declaration onto a specialization: not `visibility`,
/// which codegen reads from the pattern, `mode`, applied to a type, nor
/// `abi_tag` and `preferred_name`, which the mangler and the type printer
/// read from the template.
fn inheritable_class_attr(k: AttrKind) -> bool {
    !matches!(
        k,
        AttrKind::VISIBILITY
            | AttrKind::TYPE_VISIBILITY
            | AttrKind::MODE
            | AttrKind::ABI_TAG
            | AttrKind::PREFERRED_NAME
    )
}

/// Whether an attribute of kind `k` changes the layout of a class.
fn class_layout_attr(k: AttrKind) -> bool {
    matches!(k, AttrKind::PACKED | AttrKind::ALIGNED | AttrKind::MS_STRUCT | AttrKind::GCC_STRUCT)
}

/// Whether clang alone knows an attribute of kind `k` on a class:
/// `trivial_abi` and `warn_unused_result`.
fn clang_class_attr(k: AttrKind) -> bool {
    matches!(k, AttrKind::TRIVIAL_ABI | AttrKind::NODISCARD)
}

/// Whether `n` is a GNU `packed` or `aligned`: the layout attributes that
/// hold for a class when they come after its definition, on a friend
/// declaration ([`Sema::merge_friend_attrs`]). `ms_struct` and `gcc_struct`
/// have a check of their own there, and `alignas` is an error.
pub(crate) fn gnu_layout_attr(n: &AttrNode) -> bool {
    matches!(n.kind, AttrKind::PACKED | AttrKind::ALIGNED)
        && !matches!(n.syntax, AttrSyntax::Keyword | AttrSyntax::Cxx11)
}

/// What the attributes of a friend declaration of a class do
/// ([`Sema::merge_friend_attrs`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum FriendRule {
    /// Neither a class template nor a class in a template: no rule here
    /// (WP-6007).
    NotCovered,
    /// The layout attributes and the others named there give nothing: a
    /// friend template declared in a templated class, or one that reaches a
    /// template of an inline namespace.
    GivesNone,
    /// They merge as another declaration's.
    Merges,
}

/// The attributes of a variable template's pattern that are copied onto a
/// specialization; the others are read from the pattern (codegen's
/// `Ast::emission_attr` for `used`, `retain` and `tls_model`).
fn var_spec_attr(k: AttrKind) -> bool {
    matches!(
        k,
        AttrKind::ALIGNED
            | AttrKind::CLEANUP
            | AttrKind::ANNOTATE
            | AttrKind::PRAGMA_CLANG_SECTION
            | AttrKind::NODISCARD
            | AttrKind::SECTION
            | AttrKind::WEAK
    )
}

impl Sema<'_, '_> {
    fn attr_nodes(&self, d: DeclId) -> Vec<(AttrId, AttrNode)> {
        self.ast
            .lists
            .iter::<AttrId>(self.ast.attrs.of_decl(d))
            .map(|a| (a, *self.ast.attrs.get(a)))
            .collect()
    }

    /// Whether the newer declaration's attributes `own` keep the older one's
    /// `n` out (clang `DeclHasAttr`): one of its kind, for `annotate` one
    /// with the same text.
    fn replaces_attr(&self, own: &[(AttrId, AttrNode)], n: &AttrNode) -> bool {
        let text = |n: &AttrNode| {
            let e = self.string_lit_of(ExprId::from_raw(n.a)?)?;
            Some(self.ast.strings.bytes(self.ast.exprs.string_lit(e)))
        };
        own.iter().any(|(_, o)| {
            attr_class(o.kind) == attr_class(n.kind)
                && (n.kind != AttrKind::ANNOTATE || text(o) == text(n))
        })
    }

    /// The one place for what the attributes `own` of a friend declaration
    /// of class `d` do (spec/sema-templates.md "Attributes of a
    /// specialization", friend declarations), for a class template or a
    /// class in a template ([`Self::friend_rule`]); nothing is done for any
    /// other class. What does not count is taken out of `own`.
    ///
    /// The layout attributes merge as any other declaration's, also after
    /// the definition for each class instantiated later (g++; reported when
    /// one was instantiated before), except that an `aligned` counts only
    /// if no earlier declaration has one. When an earlier one has a
    /// *dependent* `aligned`, which nothing inherits (as in clang), they
    /// count as in clang, like the two kinds only clang knows
    /// ([`clang_class_attr`]): not on a later declaration at namespace
    /// scope, and on a friend of a member's own class for the next
    /// declaration in that class.
    ///
    /// The same kinds in a `[[...]]` between the class-key and the name give
    /// nothing: clang rejects it there and g++ ignores it (kiln accepts it,
    /// WP-5835). An `alignas` there, which clang rejects too, stays: the
    /// checks of the redeclarations' `alignas` report it.
    ///
    /// `d` is the friend declaration itself, or the earlier declaration it
    /// names when kiln makes none for it. That one may have attributes
    /// already, and the caller can attach none then, so the layout
    /// attributes move from `own` onto it here, and after the definition
    /// onto that.
    pub(crate) fn merge_friend_attrs(&mut self, d: DeclId, own: &mut Vec<AttrId>) {
        if own.is_empty() {
            return;
        }
        let rule = self.friend_rule(d);
        if rule == FriendRule::NotCovered {
            return;
        }
        let kind = |s: &Self, a: AttrId| s.ast.attrs.get(a).kind;
        own.retain(|&a| {
            let AttrNode { kind: k, syntax, .. } = *self.ast.attrs.get(a);
            let merged = class_layout_attr(k)
                || clang_class_attr(k)
                || matches!(attr_class(k), AttrKind::MAY_ALIAS | AttrKind::UNUSED);
            !merged
                || syntax == AttrSyntax::Keyword
                || rule == FriendRule::Merges && syntax != AttrSyntax::Cxx11
        });
        if rule == FriendRule::GivesNone {
            return;
        }
        let dependent = self.has_dependent_aligned(d);
        if !dependent {
            self.drop_later_friend_aligned(d, own);
        }
        let ctx = self.ast.decls.get(d).ctx();
        let member = ctx.is_some_and(|c| self.ast.decls.record(c).is_some());
        let ns = self.ast.is_file_context(d);
        let def = self.ast.definition(d);
        if let Some(def) = def {
            let counts = self.friend_layout_counts_after_def(d, def);
            let (late, rest): (Vec<AttrId>, Vec<AttrId>) =
                own.iter().partition(|&&a| gnu_layout_attr(self.ast.attrs.get(a)));
            *own = rest;
            // A class without them was instantiated already, or nothing
            // gets them.
            if !late.is_empty() && (!counts || self.has_instance(def)) {
                for &a in &late {
                    let n = *self.ast.attrs.get(a);
                    if dependent && n.kind == AttrKind::ALIGNED
                        || !self.def_has_attr_class(def, n.kind)
                    {
                        self.warn_attr_after_def(&n, def);
                    }
                }
            }
            if counts {
                self.builder().append_attrs(def, &late);
            }
        }
        let as_clang = |s: &Self, a: AttrId| {
            let k = kind(s, a);
            clang_class_attr(k) && (member || ns && s.ast.prev(d).is_some())
                || dependent && class_layout_attr(k) && (member || ns)
        };
        let (held, rest): (Vec<AttrId>, Vec<AttrId>) =
            own.iter().partition(|&&a| as_clang(self, a));
        *own = rest;
        if def.is_none() {
            let first = self.ast.first(d);
            if let Some(b) = self.classes.last_mut().filter(|b| Some(b.record) == ctx) {
                b.held_friend_attrs.extend(held.into_iter().map(|a| (first, a)));
            }
            if self.ast.attrs.of_decl(d) != ListId::EMPTY {
                let (moved, rest): (Vec<AttrId>, Vec<AttrId>) =
                    own.iter().partition(|&&a| class_layout_attr(kind(self, a)));
                self.builder().append_attrs(d, &moved);
                *own = rest;
            }
        }
    }

    /// Which rule holds for the attributes of a friend declaration in the
    /// current class of class `d` (see [`Self::merge_friend_attrs`]).
    fn friend_rule(&self, d: DeclId) -> FriendRule {
        // A new friend declaration of a class template is not linked to the
        // template yet; the template's first one is. A first one is no
        // redeclaration, and merges with nothing here.
        let first = self.ast.first(d);
        let template = self.ast.described_template(first).is_some();
        if self.ast.decls.record(d).is_none()
            || self.ast.spec_info(d).is_some()
            || self.ast.partial_spec_info(d).is_some()
            || !(template || self.ast.types.is_dependent(self.tag_type(d)))
        {
            return FriendRule::NotCovered;
        }
        // An unqualified friend names a template of the innermost enclosing
        // namespace. kiln and clang take one found in an inline namespace
        // of it for that, and clang drops the attributes; for g++ the friend
        // declares another template. A qualified one makes no declaration, and
        // the one it finds is none of a friend.
        let namespace =
            |c: Option<DeclId>| c.and_then(|c| self.namespace_around(c)).map(|n| self.ast.first(n));
        let deeper = template
            && self.ast.decls.get(d).misc().friend() != FriendKind::None
            && namespace(self.ast.decls.get(first).ctx()) != namespace(Some(self.ctx));
        if template && self.in_templated_class(Some(self.ctx)) || deeper {
            FriendRule::GivesNone
        } else {
            FriendRule::Merges
        }
    }

    /// Whether a declaration of class `d` has a dependent alignment
    /// attribute, which no other declaration inherits.
    fn has_dependent_aligned(&mut self, d: DeclId) -> bool {
        let decls: Vec<DeclId> = self.ast.attr_redecls(d).collect();
        decls
            .into_iter()
            .any(|r| self.own_aligned(r).into_iter().any(|a| self.requested_align(a).is_none()))
    }

    /// Takes out of the attributes `own` of a friend declaration of class
    /// `d` each GNU `aligned` when an earlier declaration has an alignment
    /// attribute. Units that see the declarations in another order lay the
    /// class out differently, so one that asks for another alignment is
    /// reported.
    fn drop_later_friend_aligned(&mut self, d: DeclId, own: &mut Vec<AttrId>) {
        let decls: Vec<DeclId> = self.ast.attr_redecls(d).collect();
        let mut kept: Option<(u64, AttrId)> = None;
        for a in decls.into_iter().flat_map(|r| self.own_aligned(r)).collect::<Vec<_>>() {
            let v = self.requested_align(a).unwrap_or(0);
            if kept.is_none_or(|(k, _)| v >= k) {
                kept = Some((v, a));
            }
        }
        let Some((v, k)) = kept else { return };
        for a in std::mem::take(own) {
            let n = *self.ast.attrs.get(a);
            if !(n.kind == AttrKind::ALIGNED && gnu_layout_attr(&n)) {
                own.push(a);
            } else if self.requested_align(a) != Some(v) {
                let note = self.diag(DiagId::note_previous_attribute, self.ast.attrs.get(k).loc);
                let msg = self
                    .diag(DiagId::sema_duplicate_attribute, n.loc)
                    .arg("aligned")
                    .with_note(note);
                self.emit(msg);
            }
        }
    }

    /// Whether the GNU `packed` and `aligned` of a friend declaration of
    /// class `d` after its definition `def` still count, as in g++, so that
    /// a unit with the friend before the definition and one with it after
    /// agree: for a class template and a member class of a template, whose
    /// definition `def` gets them for the specializations instantiated from
    /// then on. One instantiated before has its own copy of the attributes
    /// and stays as it is ([`Self::instances_of`]). Not with a dependent
    /// `aligned` on another declaration, nor for a class of a function
    /// template's block.
    pub(crate) fn friend_layout_counts_after_def(&mut self, d: DeclId, def: DeclId) -> bool {
        let member = || {
            let ctx = self.ast.decls.get(def).ctx();
            ctx.is_some_and(|c| self.ast.decls.record(c).is_some())
        };
        (self.ast.described_template(self.ast.first(def)).is_some() || member())
            && self.friend_rule(d) == FriendRule::Merges
            && !self.has_dependent_aligned(d)
    }

    /// The classes made so far from class `pattern`, a class template's, a
    /// partial specialization or a member class of a template, defined yet
    /// or not. An explicit specialization is not made from it.
    fn instances_of(&self, pattern: DeclId) -> Vec<DeclId> {
        let first = self.ast.first(pattern);
        // The members of the classes made from the enclosing one.
        let members = |s: &Self| -> Vec<DeclId> {
            let outer = s.ast.decls.get(first).ctx().filter(|&c| s.ast.decls.record(c).is_some());
            let outer = outer.map(|c| s.instances_of(c)).unwrap_or_default();
            let defs = outer.into_iter().filter_map(|c| s.ast.definition(c));
            defs.flat_map(|c| s.ast.members(c)).collect()
        };
        let made_from = |m: DeclId, p: DeclId| {
            self.ast.instantiated_from(m).is_some_and(|f| self.ast.first(f) == p)
        };
        let partial = self.ast.partial_spec_info(first).map(|(_, i)| i.template);
        let template = self.ast.described_template(first).or(partial).map(|t| self.ast.first(t));
        let Some(template) = template else {
            let explicit = |m| {
                let info = self.ast.member_spec_info(m);
                info.is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
            };
            let mut found = members(self);
            found.retain(|&m| {
                self.ast.decls.record(m).is_some() && made_from(m, first) && !explicit(m)
            });
            return found;
        };
        let mut templates = members(self);
        templates.retain(|&m| self.ast.template_info(m).is_some() && made_from(m, template));
        templates.push(template);
        let specs = templates.iter().flat_map(|&t| self.ast.templates.specs_of(self.ast.first(t)));
        let of_pattern = |s: &DeclId| {
            self.ast.spec_info(*s).is_some_and(|(_, i)| {
                let from = self.ast.partial_spec_info(i.from).map(|_| self.ast.first(i.from));
                i.kind != SpecKind::ExplicitSpecialization && from == partial.map(|_| first)
            })
        };
        specs.copied().filter(of_pattern).collect()
    }

    /// Whether a class was instantiated from class `pattern` already.
    fn has_instance(&self, pattern: DeclId) -> bool {
        self.instances_of(pattern).into_iter().any(|s| self.ast.definition(s).is_some())
    }

    /// Gives class declaration `d` with the attributes `own` those that
    /// [`Self::merge_friend_attrs`] held back for it in the class being
    /// defined.
    pub(crate) fn take_held_friend_attrs(&mut self, d: DeclId, own: &mut Vec<AttrId>) {
        let first = self.ast.first(d);
        let Some(b) = self.classes.last_mut().filter(|b| !b.held_friend_attrs.is_empty()) else {
            return;
        };
        let (taken, rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut b.held_friend_attrs).into_iter().partition(|&(f, _)| f == first);
        b.held_friend_attrs = rest;
        for (_, a) in taken {
            let n = *self.ast.attrs.get(a);
            let mut have = self.attr_nodes(d);
            have.extend(own.iter().map(|&o| (o, *self.ast.attrs.get(o))));
            if n.kind != AttrKind::ALIGNED && self.replaces_attr(&have, &n) {
                continue;
            }
            if self.ast.attrs.of_decl(d) == ListId::EMPTY {
                own.push(a);
            } else {
                self.builder().append_attrs(d, &[a]);
            }
        }
    }

    /// The alignment attributes that a specialization formed from `from`, a
    /// declaration of a namespace-scope variable template or of a partial
    /// specialization of one, has besides the first declaration's, each with
    /// its declaration (clang has none; spec/sema-templates.md "Attributes
    /// of a specialization", Deviations):
    ///
    /// * the definition's `alignas`: a declaration that is not a definition
    ///   may leave it out ([dcl.align]);
    /// * for a partial specialization, those of all later declarations, as
    ///   g++ has them.
    ///
    /// The strictest of all counts. A declaration after the specialization
    /// was formed comes too late, so [`Self::late_var_spec_attrs`] has no
    /// such step.
    fn later_var_alignments(&self, from: DeclId) -> Vec<(DeclId, AttrId, AttrNode)> {
        let first = self.ast.first(from);
        let member = self.ast.decls.get(first).ctx().is_some_and(|c| {
            self.ast.decls.get(c).kind().payload() == kiln_ast::decl::PayloadClass::Record
        });
        // Only a shortcut: `var_spec_attr_decls` gives a member's already.
        if member {
            return Vec::new();
        }
        let partial = self.ast.partial_spec_info(first).is_some();
        let mut later: Vec<DeclId> =
            self.ast.redecls_of(first).take_while(|&d| d != first).collect();
        later.reverse();
        let mut out = Vec::new();
        for d in later {
            let mut own = self.attr_nodes(d);
            own.retain(|(_, n)| {
                n.kind == AttrKind::ALIGNED
                    && (partial || n.syntax == AttrSyntax::Keyword && self.ast.is_var_definition(d))
            });
            out.extend(own.into_iter().map(|(a, n)| (d, a, n)));
        }
        out
    }

    /// Gives class specialization `spec` the alignment attributes that the
    /// last of its pattern's declarations `chain` (oldest first) inherits.
    /// They are never dependent: a copy says what the pattern's does.
    pub(crate) fn inherit_aligned_of_chain(&mut self, spec: DeclId, chain: &[DeclId]) {
        let mut out = Vec::new();
        for a in self.inherited_aligned_of_chain(chain) {
            let n = *self.ast.attrs.get(a);
            out.push(self.ast.attrs.push(n));
        }
        self.builder().append_attrs(spec, &out);
    }

    /// Instantiates onto `v`, a specialization of a variable template
    /// formed from pattern declaration `from`, the attributes of the
    /// definition `def` seen since: those of a member template's
    /// out-of-line one (clang `InstantiateVariableDefinition` merges it
    /// with the declaration instantiated before).
    pub(crate) fn late_var_spec_attrs(
        &mut self,
        v: DeclId,
        from: DeclId,
        def: DeclId,
        args: &MultiLevelArgs,
    ) {
        let had = self.ast.var_spec_attr_decls(from);
        let mut decls = self.ast.var_spec_attr_decls(def);
        decls.retain(|d| !had.contains(d));
        if decls.is_empty() {
            return;
        }
        let ctx = self.ast.decls.get(v).ctx().unwrap_or(self.ast.tu);
        let pairs = self.inst_context_pairs(ctx);
        self.in_inst_context(ctx, |s| {
            let mut sub = Substituter::new(s, args);
            sub.map_contexts(&pairs);
            for d in decls {
                sub.merge_var_attrs(v, d);
            }
        });
    }
}

impl Substituter<'_, '_, '_> {
    /// Instantiates onto class specialization `spec` the attributes its
    /// pattern's definition `def` inherits from the pattern's earlier
    /// declarations.
    pub(crate) fn inherited_class_attrs(&mut self, spec: DeclId, def: DeclId) {
        let ast = &self.sema.ast;
        if ast.prev(def).is_none() || ast.class_keeps_own_attrs(def) {
            return;
        }
        let mut chain: Vec<DeclId> = ast.self_and_prev(def).collect();
        chain.reverse();
        let earlier = &chain[..chain.len() - 1];
        if earlier.iter().all(|&r| ast.attrs.of_decl(r) == ListId::EMPTY) {
            return;
        }
        let mut inherited: Vec<(DeclId, AttrId, AttrNode)> = Vec::new();
        for pair in chain.windows(2) {
            let old = self.sema.attr_nodes(pair[0]).into_iter();
            inherited.extend(
                old.filter(|(_, n)| n.kind != AttrKind::ALIGNED && inheritable_class_attr(n.kind))
                    .map(|(a, n)| (pair[0], a, n)),
            );
            let own = self.sema.attr_nodes(pair[1]);
            inherited.retain(|(_, _, n)| !self.sema.replaces_attr(&own, n));
        }
        // Those a use of the specialization instantiated already
        // (`deprecated`, `unavailable`).
        let have = self.sema.attr_nodes(spec);
        inherited.retain(|(_, _, n)| !self.sema.replaces_attr(&have, n));
        let mut out = Vec::new();
        for (r, a, n) in inherited {
            out.extend(self.subst_attr_nodes(spec, r, &[(a, n)]));
        }
        if self.sema.image_aligned_waits(&chain) {
            // The operands are not in yet, and they decide.
            self.sema.builder().append_attrs(spec, &out);
            self.sema.image_merge_aligned_later(spec, chain);
        } else {
            self.sema.builder().append_attrs(spec, &out);
            self.sema.inherit_aligned_of_chain(spec, &chain);
        }
    }

    /// Instantiates the attributes of a variable template's pattern
    /// declaration `from` onto its new specialization `spec`
    /// (`Ast::var_spec_attr_decls`).
    pub(crate) fn var_spec_attrs(&mut self, spec: DeclId, from: DeclId) {
        self.copy_annotations(spec, from);
        for d in self.sema.ast.var_spec_attr_decls(from) {
            self.merge_var_attrs(spec, d);
        }
        for (d, a, n) in self.sema.later_var_alignments(from) {
            let out = self.subst_attr_nodes(spec, d, &[(a, n)]);
            self.sema.builder().append_attrs(spec, &out);
        }
    }

    /// Merges the instantiated attributes of pattern declaration `d` with
    /// those of the earlier ones on `spec`, by kind; the strictest
    /// alignment attribute counts, so all of them are kept.
    fn merge_var_attrs(&mut self, spec: DeclId, d: DeclId) {
        let mut own = self.sema.attr_nodes(d);
        own.retain(|(_, n)| var_spec_attr(n.kind));
        if own.is_empty() {
            return;
        }
        for (a, n) in self.sema.attr_nodes(spec) {
            if n.kind != AttrKind::ALIGNED
                && n.kind != AttrKind::PRAGMA_CLANG_SECTION
                && self.sema.replaces_attr(&own, &n)
            {
                self.sema.builder().remove_attr(spec, a);
            }
        }
        let out = self.subst_attr_nodes(spec, d, &own);
        self.sema.builder().append_attrs(spec, &out);
    }
}
