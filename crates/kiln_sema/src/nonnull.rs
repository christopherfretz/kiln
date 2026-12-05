//! GNU `nonnull` and `returns_nonnull` (clang `NonNullAttr` /
//! `ReturnsNonNullAttr`; spec/sema.md §5.27): the argument checks of
//! clang's `handleNonNullAttr` / `handleReturnsNonNullAttr`, and the
//! queries the always-non-null warnings ask (`null_compare.rs`).

use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax};
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::RawId;
use kiln_ast::{AttrId, DeclId, ExprId, ListId, QualType};
use kiln_diag::DiagId;
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::attr_index::{ParamIndexUse, raw_index_expr};
use crate::decl::AttrArg;

impl Sema<'_, '_> {
    /// `nonnull(n, ...)` as written. Its expressions are checked against
    /// the declaration in `check_decl_attrs`.
    pub(crate) fn nonnull_attribute(
        &mut self,
        syntax: AttrSyntax,
        args: &[AttrArg],
        loc: Loc,
    ) -> AttrId {
        let words: Vec<u32> = args.iter().map(raw_index_expr).collect();
        let a = self.ast.lists.push_raw(&words).raw();
        let flags = AttrNode::WRITTEN_PARAMETER_INDICES;
        let node = AttrNode { kind: AttrKind::NONNULL, syntax, flags, loc, a, b: 0 };
        self.ast.attrs.push(node)
    }

    /// A parameter attribute or a GCC probe has no prototype to index.
    pub(crate) fn fold_nonnull_operands(&mut self, attr: AttrId, node: AttrNode) -> bool {
        if node.flags & AttrNode::WRITTEN_PARAMETER_INDICES == 0 {
            return true;
        }
        let shown = format!("'{}'", self.attr_shown(&node, "nonnull"));
        let list = ListId::from_raw(node.a).unwrap_or(ListId::EMPTY);
        let written = self.ast.lists.get(list).to_vec();
        let mut indices = Vec::with_capacity(written.len());
        for (i, raw) in written.into_iter().enumerate() {
            let (operand, expr) = self.attr_index_operand(&shown, node.loc, i + 1, raw);
            let Some(n) = self.attr_index_integer(operand, expr) else { return false };
            let at = expr.map_or(node.loc, |e| self.ast.exprs.get(e).loc());
            indices.push(self.attr_index_literal(u32::try_from(n).unwrap_or(u32::MAX), at));
        }
        self.store_nonnull_operands(attr, node, &indices);
        true
    }

    fn store_nonnull_operands(&mut self, attr: AttrId, node: AttrNode, indices: &[ExprId]) {
        let list = self.ast.lists.push(indices);
        self.ast.attrs.set_args(attr, list.raw(), 0);
        self.ast.attrs.set_flags(attr, node.flags & !AttrNode::WRITTEN_PARAMETER_INDICES);
    }

    /// clang `handleNonNullAttr` for `nonnull` attribute `a` on
    /// declaration `d` of kind `kind`: a function (or method), or a
    /// typedef, alias, variable or member of prototyped function (pointer
    /// or reference) type (clang `HasFunctionProto`, WP-1675); each
    /// index names a parameter (one-based; 1 is `this` in an implicit
    /// object member function, which is an error), a variadic function
    /// takes any positive index. An index naming a non-pointer parameter
    /// is dropped with a warning; when every index is dropped the
    /// attribute names every parameter, as in clang. Without indices, a
    /// function with no pointer parameter (and not variadic) is warned.
    /// False drops the attribute.
    pub(crate) fn check_nonnull_attr(
        &mut self,
        d: DeclId,
        kind: DeclKind,
        a: AttrId,
        node: AttrNode,
    ) -> bool {
        if node.is_checked() {
            return true;
        }
        let shown = format!("'{}'", self.attr_shown(&node, "nonnull"));
        if kind == DeclKind::ParmVar {
            return self.fold_nonnull_operands(a, node);
        }
        let ty = self.ast.decls.get(d).ty();
        let proto = if kind.is_function() {
            ty.and_then(|t| self.ast.types.proto(t))
        } else {
            // clang `HasFunctionProto` (`getFunctionType`): a typedef,
            // alias, variable or member whose type is a prototyped
            // function, or a pointer or reference to one (WP-1675).
            ty.and_then(|t| {
                let f = match self.ast.types.pointee(t) {
                    Some(p) if !self.is_member_pointer(t) => p,
                    _ => t,
                };
                self.ast.types.proto(f).filter(|p| !p.info().no_proto())
            })
        };
        let Some(proto) = proto.copied().filter(|p| self.attr_has_param_types(d, *p)) else {
            let msg = self
                .diag(DiagId::sema_attribute_wrong_decl_type, node.loc)
                .arg(shown)
                .arg("functions, methods, and parameters");
            self.emit(msg);
            return false;
        };
        let slots = self.attr_param_slots(d, proto);
        let params = self.ast.types.params(&proto).to_vec();
        let variadic = proto.variadic();
        // Clang's nonnull lowering omits the temporarily visible object
        // slot of an out-of-line static redeclaration.
        let correction = u32::from(self.attr_inherited_static(d));
        let raw_indices = node.flags & AttrNode::WRITTEN_PARAMETER_INDICES != 0;
        let written = ListId::from_raw(node.a).unwrap_or(ListId::EMPTY);
        let written = self.ast.lists.get(written).to_vec();
        let mut kept = Vec::with_capacity(written.len());
        for (i, &raw) in written.iter().enumerate() {
            let (operand, expr) = self.attr_index_operand(&shown, node.loc, i + 1, raw);
            let n = if raw_indices {
                let Some(n) = self.attr_index_integer(operand, expr) else { return false };
                u32::try_from(n).unwrap_or(u32::MAX)
            } else {
                expr.and_then(|e| self.ast.exprs.int_value(e))
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0)
            };
            let Some(e) = expr else { return false };
            let Some(slot) =
                self.check_attr_param_index(slots, operand, u64::from(n), ParamIndexUse::Variadic)
            else {
                return false;
            };
            let p = slot.parameter().map(|k| params[k]);
            if let Some(p) = p
                && !self.nonnull_pointer_type(p)
            {
                let msg = self
                    .diag(DiagId::sema_attribute_pointer_args_only, node.loc)
                    .arg(shown.clone())
                    .range(self.expr_range(e));
                self.emit(msg);
                continue;
            }
            let resolved = if raw_indices {
                self.attr_index_literal(n - correction, self.ast.exprs.get(e).loc())
            } else {
                e
            };
            kept.push(resolved);
        }
        if written.is_empty()
            && !node.loc.is_macro()
            && !variadic
            && !params
                .iter()
                .any(|&p| self.ast.types.is_dependent(p) || self.nonnull_pointer_type(p))
        {
            let msg = self.diag(DiagId::sema_attribute_nonnull_no_pointers, node.loc);
            self.emit(msg);
        }
        self.store_nonnull_operands(a, node, &kept);
        true
    }

    /// clang `handleReturnsNonNullAttr`: on a function returning a
    /// pointer (or a dependent type).
    pub(crate) fn check_returns_nonnull_attr(
        &mut self,
        d: DeclId,
        kind: DeclKind,
        node: AttrNode,
    ) -> bool {
        let shown = format!("'{}'", self.attr_shown(&node, "returns_nonnull"));
        let proto = self.ast.decls.get(d).ty().and_then(|t| self.ast.types.proto(t));
        let Some(ret) = proto.filter(|_| kind.is_function()).map(kiln_ast::types::FuncProto::ret)
        else {
            let msg = self
                .diag(DiagId::sema_attribute_wrong_decl_type, node.loc)
                .arg(shown)
                .arg("Objective-C methods and functions");
            self.emit(msg);
            return false;
        };
        if !self.nonnull_pointer_type(ret) {
            let msg = self.diag(DiagId::sema_attribute_pointers_only, node.loc).arg(shown);
            self.emit(msg);
            return false;
        }
        true
    }

    /// clang `isValidPointerAttrType` without references: a pointer
    /// (through a reference), or a dependent type from clang 22 on
    /// (clang 19 warns on a template parameter type).
    fn nonnull_pointer_type(&self, t: QualType) -> bool {
        let t = self.non_reference(t);
        (self.clang_compat >= 22 && self.ast.types.is_dependent(t)) || self.ast.types.is_pointer(t)
    }

    /// `nonnull` parameter attributes (`void f(__attribute__((nonnull))
    /// int *p)`) on a parameter of non-pointer type are dropped with a
    /// warning underlining the parameter-declaration `range` (clang
    /// `handleNonNullAttrParameter`).
    pub(crate) fn check_param_nonnull_attrs(
        &mut self,
        ty: QualType,
        range: Span,
        attrs: &mut Vec<AttrId>,
    ) {
        if !attrs.iter().any(|&a| self.ast.attrs.get(a).kind == AttrKind::NONNULL) {
            return;
        }
        let pointer = self.nonnull_pointer_type(ty);
        attrs.retain(|&a| {
            let node = *self.ast.attrs.get(a);
            if node.kind != AttrKind::NONNULL {
                return true;
            }
            if pointer {
                return self.fold_nonnull_operands(a, node);
            }
            let shown = format!("'{}'", self.attr_shown(&node, "nonnull"));
            let msg = self
                .diag(DiagId::sema_attribute_pointer_args_only, node.loc)
                .arg(shown)
                .range(range);
            self.emit(msg);
            false
        });
    }

    /// The `nonnull` attribute that makes parameter `p` non-null, with
    /// whether it is the parameter's own (clang
    /// `DiagnoseAlwaysNonNullPointer`): the parameter's own, on any
    /// declaration of its function; else one on a declaration of the
    /// function naming every parameter or `p`'s index. A function
    /// template's pattern has none (clang skips it until specialized).
    pub(crate) fn nonnull_param_attr(&self, p: DeclId) -> Option<(AttrNode, bool)> {
        let index = self.ast.decls.param(p)?.index;
        let f = self.ast.decls.get(p).ctx().filter(|&f| self.ast.decls.function(f).is_some())?;
        let redecls = |s: &Self| {
            let mut v = Vec::new();
            let mut cur = Some(f);
            while let Some(x) = cur
                && v.len() < 4096
            {
                v.push(x);
                cur = s.ast.prev(x);
            }
            v
        };
        let chain = redecls(self);
        for &g in &chain {
            let q = self.param_decls(g).get(usize::from(index)).copied();
            if let Some(a) = q.and_then(|q| self.find_attr(q, AttrKind::NONNULL)) {
                return Some((*self.ast.attrs.get(a), true));
            }
        }
        if self.ast.described_template(f).is_some() {
            return None;
        }
        let this = u64::from(if self.clang_compat < 22 {
            self.is_instance_member(f)
        } else {
            self.is_implicit_object_member(f)
        });
        let want = u64::from(index) + 1 + this;
        for &g in &chain {
            for a in self.ast.lists.iter::<AttrId>(self.ast.attrs.of_decl(g)) {
                let node = self.ast.attrs.get(a);
                if node.kind != AttrKind::NONNULL {
                    continue;
                }
                let list = ListId::from_raw(node.a).unwrap_or(ListId::EMPTY);
                let mut idx = self.ast.lists.iter::<ExprId>(list).peekable();
                if idx.peek().is_none()
                    || idx.any(|e| self.ast.exprs.int_value(e).is_some_and(|n| n == want))
                {
                    return Some((*node, false));
                }
            }
        }
        None
    }

    /// Whether `d`'s parameter `p` is assigned or has its address taken
    /// earlier in the current function (clang `ModifiedNonNullParams`).
    pub(crate) fn nonnull_param_modified(&self, p: DeclId) -> bool {
        self.func.as_ref().is_none_or(|f| f.modified_params.contains(&p))
    }

    /// Records that parameter `e` (a `DeclRefExpr`) is assigned or has
    /// its address taken (clang `RecordModifiableNonNullParam`).
    pub(crate) fn record_modified_param(&mut self, e: ExprId) {
        if self.ast.exprs.get(e).kind() != kiln_ast::expr::ExprKind::DeclRefExpr {
            return;
        }
        let d = self.ast.exprs.decl(e);
        if self.ast.decls.get(d).kind() != DeclKind::ParmVar {
            return;
        }
        if let Some(f) = self.func.as_mut()
            && !f.modified_params.contains(&d)
        {
            f.modified_params.push(d);
        }
    }
}
