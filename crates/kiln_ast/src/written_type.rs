//! What a type holds only as it is written: the facts that typedef-names
//! carry and the canonical type drops, apart from the alignment of
//! `layout_sugar`. Code generation asks these functions, and so does the
//! outcome digest (spec/sema.md "Outcome digest"), which writes every such
//! fact beside the key of the canonical type.

use crate::Ast;
use crate::attr::{AttrKind, AttrNode};
use crate::types::TypeView;
use crate::{AttrId, DeclId, QualType};

impl Ast {
    /// The attribute of kind `kind` that `d`'s entity has, that of the
    /// latest declaration first ([`Self::attr_redecls`]).
    #[must_use]
    pub fn entity_attr(&self, d: DeclId, kind: AttrKind) -> Option<AttrNode> {
        self.attr_redecls(d).find_map(|r| {
            self.lists
                .iter::<AttrId>(self.attrs.of_decl(r))
                .map(|a| *self.attrs.get(a))
                .find(|n| n.kind == kind)
        })
    }

    /// GNU `may_alias` on `q` (clang `TypeHasMayAlias`): on its class or
    /// enumeration (any declaration of it), or on a typedef-name in its
    /// sugar, the outermost first (so the check sees `q` as written).
    #[must_use]
    pub fn type_may_alias(&self, q: QualType) -> bool {
        if let TypeView::Record(d) | TypeView::Enum(d) = self.types.canonical_view(q)
            && self.entity_attr(d, AttrKind::MAY_ALIAS).is_some()
        {
            return true;
        }
        let mut t = q;
        loop {
            if let TypeView::Typedef { decl, .. } = self.types.view(t.ty())
                && self.entity_attr(decl, AttrKind::MAY_ALIAS).is_some()
            {
                return true;
            }
            let next = self.types.desugar_once(t);
            if next.ty() == t.ty() {
                return false;
            }
            t = next;
        }
    }

    /// The first typedef-name in the sugar of `q` (clang
    /// `getAs<TypedefType>`).
    #[must_use]
    pub fn first_typedef(&self, mut q: QualType) -> Option<DeclId> {
        loop {
            if let TypeView::Typedef { decl, .. } = self.types.view(q.ty()) {
                return Some(decl);
            }
            let next = self.types.desugar_once(q);
            if next.ty() == q.ty() {
                return None;
            }
            q = next;
        }
    }

    /// The `align_value` attribute of the first typedef-name in the sugar
    /// of `q`.
    #[must_use]
    pub fn typedef_align_value(&self, q: QualType) -> Option<AttrNode> {
        self.entity_attr(self.first_typedef(q)?, AttrKind::ALIGN_VALUE)
    }

    /// The types that `q` as written is made of, one level down and with
    /// their sugar: a pointee, an element, or the return type and the
    /// parameters of a function. Empty for a type that is written without
    /// sugar from here on. `None` when a kind of sugar hides them.
    #[must_use]
    pub fn written_parts(&self, q: QualType) -> Option<Vec<QualType>> {
        let types = &self.types;
        let mut x = q;
        loop {
            if types.is_canonical(x.ty()) {
                return Some(Vec::new());
            }
            match types.view(x.ty()) {
                TypeView::Pointer(p)
                | TypeView::LValueRef(p)
                | TypeView::RValueRef(p)
                | TypeView::MemberPointer { pointee: p, .. }
                | TypeView::IncompleteArray(p)
                | TypeView::VariableArray { elem: p, .. }
                | TypeView::DependentSizedArray { elem: p, .. }
                | TypeView::Vector { elem: p, .. }
                | TypeView::DependentVector { elem: p, .. }
                | TypeView::Complex(p)
                | TypeView::Atomic(p) => return Some(vec![p]),
                TypeView::ConstantArray(a) => return Some(vec![a.elem]),
                TypeView::Function(p) => {
                    let mut parts = vec![p.ret()];
                    parts.extend(types.params(&p));
                    return Some(parts);
                }
                // Written with a width that is an expression.
                TypeView::BitInt { .. } => return Some(Vec::new()),
                // `desugar_once` of these is the canonical type.
                TypeView::QualifiedArray { base, .. } => x = QualType::unqual(base),
                TypeView::ExtQual { base, .. } => x = base,
                // `desugar_once` keeps one that names another spelling of
                // itself (`tuple<A...>` with the pack substituted).
                TypeView::TemplateSpecialization { underlying: Some(u), .. }
                    if u.ty() != x.ty() =>
                {
                    x = u;
                }
                _ => {
                    let next = types.desugar_once(x);
                    if next.ty() == x.ty() {
                        return None;
                    }
                    x = next;
                }
            }
        }
    }
}
