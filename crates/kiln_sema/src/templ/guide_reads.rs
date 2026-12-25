//! What a deduction guide reads that no record shows (WP-6475, spec/ast.md
//! §18.14.11).
//!
//! `G(x)` in a key names the template `G`. Which guide it chose has no row,
//! and the class that the guide gives, `G<IC<int, v<U>>>`, is on the key's
//! list as `G<IC<int, 1>>`: nothing leads to `v`. So the key that a class
//! template argument deduction is written in counts one lookup, unless the
//! guide only puts names together, as `vector(It, It) -> vector<pair<It, It>>`
//! does.

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::types::{ArgView, ExcSpec, ExprOperand, FuncProto, Nns, TemplateArg, TypeView};
use kiln_ast::written_refs::ExtentChargeEvent;
use kiln_ast::{DeclId, ExprId, NnsId, QualType};

use crate::Sema;

impl Sema<'_> {
    /// Class template argument deduction chose guide `pattern` (the written
    /// one, or that of a constructor) and gave `result`: charges the
    /// innermost holder when what the guide reads has no record.
    pub(super) fn note_guide_reads(&mut self, pattern: DeclId, result: QualType) {
        if self.ast.written_refs.subst_keys_on()
            && self.key_edges_open()
            && !self.guide_only_names(pattern, result)
        {
            self.note_extent_miss(None, ExtentChargeEvent::DeducedType);
        }
    }

    fn guide_only_names(&self, pattern: DeclId, result: QualType) -> bool {
        let ast = &self.ast;
        // The arguments that no parameter gives come from the defaults of the
        // class template.
        let class = ast.types.as_record(result).and_then(|d| ast.spec_info(d));
        let defaults = class.is_none_or(|(_, c)| self.defaults_only_name(c.template));
        if !defaults || ast.decls.get(pattern).has(DeclFlags::IMPLICIT) {
            return defaults;
        }
        let ty = ast.decls.get(pattern).ty().unwrap_or(QualType::ERROR);
        ast.types.proto_of(ty.ty()).or_else(|| ast.types.proto(ty)).is_some_and(|p| {
            self.proto_only_names(&p)
                && ast.described_template(pattern).is_none_or(|t| self.defaults_only_name(t))
        })
    }

    /// Whether every default argument of template `t` only names.
    fn defaults_only_name(&self, t: DeclId) -> bool {
        let Some(info) = self.ast.template_info(t) else { return false };
        let params = self.ast.templates.param_list(info.params).params;
        self.ast.lists.iter::<DeclId>(params).all(|p| {
            self.template_default(p).is_none_or(|a| {
                // A constant that depends on nothing is a part of the head.
                matches!(a.view(), ArgView::Value { .. }) || self.arg_only_names(a)
            })
        })
    }

    fn proto_only_names(&self, p: &FuncProto) -> bool {
        let exc = match self.ast.types.exc_spec(p) {
            ExcSpec::NoexceptExpr { expr: e, .. } => self.names_parameter(e),
            _ => true,
        };
        exc && self.type_only_names(p.ret())
            && self.ast.types.params(p).iter().all(|&t| self.type_only_names(t))
    }

    fn arg_only_names(&self, a: TemplateArg) -> bool {
        match a.view() {
            ArgView::Type(t) => self.type_only_names(t),
            ArgView::Template(_) | ArgView::TemplateExpansion { .. } => true,
            ArgView::Pack(l) => self.ast.types.args(l).iter().all(|&a| self.arg_only_names(a)),
            ArgView::Expr { expr, .. } => self.names_parameter(expr),
            ArgView::Value { .. } | ArgView::Profile(_) | ArgView::Null => false,
        }
    }

    fn names_parameter(&self, e: ExprId) -> bool {
        self.nttp_decl_of_expr(e).is_some()
    }

    /// Whether type `t`, as written, is made of parameters, of classes and
    /// enumerations that it names, and of types over such: no alias template,
    /// no member of a specialization, no expression.
    fn type_only_names(&self, t: QualType) -> bool {
        let types = &self.ast.types;
        match types.view(t) {
            TypeView::Builtin(_)
            | TypeView::Enum(_)
            | TypeView::TemplateTypeParm(_)
            | TypeView::CanonTemplateTypeParm { .. }
            | TypeView::InjectedClassName { .. } => true,
            TypeView::Pointer(t)
            | TypeView::LValueRef(t)
            | TypeView::RValueRef(t)
            | TypeView::Paren(t)
            | TypeView::IncompleteArray(t)
            | TypeView::ExtQual { base: t, .. }
            | TypeView::PackExpansion { pattern: t, .. }
            | TypeView::Decayed { original: t, .. }
            | TypeView::Using { underlying: t, .. } => self.type_only_names(t),
            TypeView::QualifiedArray { base, .. } => self.type_only_names(QualType::unqual(base)),
            TypeView::ConstantArray(a) => self.type_only_names(a.elem),
            TypeView::DependentSizedArray { elem, size } => {
                self.type_only_names(elem)
                    && matches!(size, ExprOperand::Expr(e) if self.names_parameter(e))
            }
            TypeView::MemberPointer { pointee, class } => {
                self.type_only_names(pointee) && self.type_only_names(QualType::unqual(class))
            }
            TypeView::Function(p) => self.proto_only_names(&p),
            TypeView::Record(d) => self
                .ast
                .spec_info(d)
                .is_none_or(|(_, s)| types.args(s.args).iter().all(|&a| self.arg_only_names(a))),
            TypeView::Typedef { decl, underlying } => {
                self.ast
                    .semantic_parent(decl)
                    .is_none_or(|c| self.ast.decls.get(c).kind() != DeclKind::CXXRecord)
                    && self.type_only_names(underlying)
            }
            TypeView::Elaborated { nns, named, .. } => {
                nns.is_none_or(|n| self.nns_only_names(n)) && self.type_only_names(named)
            }
            TypeView::TemplateSpecialization { args, alias, .. } => {
                !alias && types.args(args).iter().all(|&a| self.arg_only_names(a))
            }
            _ => false,
        }
    }

    /// Whether nested-name-specifier `n` names namespaces alone.
    fn nns_only_names(&self, n: NnsId) -> bool {
        matches!(
            self.ast.types.nns_view(n),
            Nns::Global | Nns::Namespace { .. } | Nns::NamespaceAlias { .. }
        )
    }
}
