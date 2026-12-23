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

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::ids::ListId;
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
    fn replaces_attr(own: &[(AttrId, AttrNode)], n: &AttrNode) -> bool {
        own.iter().any(|(_, o)| {
            attr_class(o.kind) == attr_class(n.kind) && (n.kind != AttrKind::ANNOTATE || o.a == n.a)
        })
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
            inherited.retain(|(_, _, n)| !Sema::replaces_attr(&own, n));
        }
        // Those a use of the specialization instantiated already
        // (`deprecated`, `unavailable`).
        let have = self.sema.attr_nodes(spec);
        inherited.retain(|(_, _, n)| !Sema::replaces_attr(&have, n));
        let mut out = Vec::new();
        for (r, a, n) in inherited {
            out.extend(self.subst_attr_nodes(spec, r, &[(a, n)]));
        }
        if self.sema.image_aligned_waits(&chain) {
            // The operands are not in yet: every earlier alignment
            // attribute is instantiated, and those the definition does not
            // inherit are taken off when they are.
            let mut candidates = Vec::new();
            for &r in earlier {
                for a in self.sema.own_aligned(r) {
                    let n = *self.sema.ast.attrs.get(a);
                    let made = self.subst_attr_nodes(spec, r, &[(a, n)]);
                    candidates.extend(made.iter().map(|&m| (m, a)));
                    out.extend(made);
                }
            }
            self.sema.image_merge_aligned_later(spec, chain.clone(), candidates);
        } else {
            // Never dependent: a copy says what the pattern's does.
            for a in self.sema.inherited_aligned_of_chain(&chain) {
                let n = *self.sema.ast.attrs.get(a);
                out.push(self.sema.ast.attrs.push(n));
            }
        }
        self.sema.builder().append_attrs(spec, &out);
    }

    /// Instantiates the attributes of a variable template's pattern
    /// declaration `from` onto its new specialization `spec`
    /// (`Ast::var_spec_attr_decls`).
    pub(crate) fn var_spec_attrs(&mut self, spec: DeclId, from: DeclId) {
        self.copy_annotations(spec, from);
        for d in self.sema.ast.var_spec_attr_decls(from) {
            self.merge_var_attrs(spec, d);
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
                && Sema::replaces_attr(&own, &n)
            {
                self.sema.builder().remove_attr(spec, a);
            }
        }
        let out = self.subst_attr_nodes(spec, d, &own);
        self.sema.builder().append_attrs(spec, &out);
    }
}
