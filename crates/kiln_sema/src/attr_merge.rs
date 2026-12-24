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
//!   have no part in it.
//! * A variable is instantiated from its pattern's first declaration
//!   alone, a member variable template also from its out-of-line
//!   definition (`Ast::var_spec_attr_decls`).
//!   Its alignment also counts the definition's `alignas` ([dcl.align]) and
//!   a partial specialization's every alignment attribute (g++), which
//!   clang ignores (`Sema::later_var_alignments`).

use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
use kiln_ast::ids::{ExprId, ListId, RawId};
use kiln_ast::{AttrId, DeclId};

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
    /// class in a template; nothing is done for any other class. What does
    /// not count is taken out of `own`.
    ///
    /// The layout attributes merge as any other declaration's, except that
    /// an `aligned` counts only if no earlier declaration has one. The two
    /// kinds only clang knows ([`clang_class_attr`]) count as in clang: not
    /// on a later declaration at namespace scope, and on a friend of a
    /// member's own class for the next declaration in that class. A friend
    /// template declared in a templated class gives none of these, nor
    /// `may_alias` or `unused`.
    ///
    /// The same kinds in a `[[...]]` between the class-key and the name give
    /// nothing either: clang rejects it there and g++ ignores it (kiln
    /// accepts it, WP-5835). An `alignas` there, which clang rejects too,
    /// stays: the checks of the redeclarations' `alignas` report it.
    ///
    /// `d` is the friend declaration itself, or the earlier declaration it
    /// names when kiln makes none for it. That one may have attributes
    /// already, and the caller can attach none then, so the layout
    /// attributes move from `own` onto it here; not once the class is
    /// defined, when a specialization may have been laid out.
    pub(crate) fn merge_friend_attrs(&mut self, d: DeclId, own: &mut Vec<AttrId>) {
        // A new friend declaration of a class template is not linked to the
        // template yet; the template's first one is. A first one is no
        // redeclaration, and merges with nothing here.
        let template = self.ast.described_template(self.ast.first(d)).is_some();
        if own.is_empty()
            || self.ast.decls.record(d).is_none()
            || self.ast.spec_info(d).is_some()
            || self.ast.partial_spec_info(d).is_some()
            || !(template || self.ast.types.is_dependent(self.tag_type(d)))
        {
            return;
        }
        let kind = |s: &Self, a: AttrId| s.ast.attrs.get(a).kind;
        let none = template && self.in_templated_class(Some(self.ctx));
        own.retain(|&a| {
            let AttrNode { kind: k, syntax, .. } = *self.ast.attrs.get(a);
            let merged = class_layout_attr(k)
                || clang_class_attr(k)
                || matches!(attr_class(k), AttrKind::MAY_ALIAS | AttrKind::UNUSED);
            !merged || syntax == AttrSyntax::Keyword || !none && syntax != AttrSyntax::Cxx11
        });
        if none {
            return;
        }
        let ctx = self.ast.decls.get(d).ctx();
        let defined = self.ast.definition(d).is_some();
        let member = ctx.is_some_and(|c| self.ast.decls.record(c).is_some());
        if member || self.ast.is_file_context(d) && self.ast.prev(d).is_some() {
            let (held, rest): (Vec<AttrId>, Vec<AttrId>) =
                own.iter().partition(|&&a| clang_class_attr(kind(self, a)));
            *own = rest;
            let first = self.ast.first(d);
            if !defined && let Some(b) = self.classes.last_mut().filter(|b| Some(b.record) == ctx) {
                b.held_friend_attrs.extend(held.into_iter().map(|a| (first, a)));
            }
        }
        if self.ast.attr_redecls(d).any(|r| !self.own_aligned(r).is_empty()) {
            own.retain(|&a| {
                let n = self.ast.attrs.get(a);
                n.kind != AttrKind::ALIGNED || n.syntax == AttrSyntax::Keyword
            });
        }
        if !defined && self.ast.attrs.of_decl(d) != ListId::EMPTY {
            let (moved, rest): (Vec<AttrId>, Vec<AttrId>) =
                own.iter().partition(|&&a| class_layout_attr(kind(self, a)));
            self.builder().append_attrs(d, &moved);
            *own = rest;
        }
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
            if self.replaces_attr(&have, &n) {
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
