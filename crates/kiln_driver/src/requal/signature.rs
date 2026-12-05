//! Written expression positions that can affect an Itanium signature.

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprDeps, ExprKind};
use kiln_ast::ids::{ExprId, TemplateParamListId, TypeId};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{Loc, SourceManager, Span};

use super::position::{Positions, contains};

pub(super) struct SignaturePositions {
    expressions: Positions<()>,
    lambda_bodies: Positions<()>,
}

impl SignaturePositions {
    pub(super) fn new(ast: &Ast, sm: &SourceManager) -> Self {
        let mut operands = Vec::new();
        let mut seen = FxHashSet::default();
        let mut constraints = Vec::new();
        let mut lambda_bodies = Vec::new();
        for d in ast.decls.ids() {
            let decl = ast.decls.get(d);
            if let Some(body) = ast
                .decls
                .record(d)
                .and_then(|r| r.lambda)
                .and_then(|id| ast.exprs.lambdas.get(id).body)
                && let Some(end) = ast.stmts.end_loc(body)
            {
                lambda_bodies.push((Span::new(ast.stmts.get(body).loc(), end.with_offset(1)), ()));
            }
            if !decl.kind().is_function() || !decl.loc().is_valid() {
                continue;
            }
            let template = ast.described_template(d).and_then(|t| ast.template_info(t));
            if let Some(info) = template {
                head_expressions(ast, info.params, &mut seen, &mut operands, &mut constraints);
            }
            constraints.extend(ast.templates.trailing_requires.get(d).copied());
            let Some(proto) = ast
                .decls
                .written_decl_type(d)
                .into_iter()
                .chain(decl.ty())
                .find_map(|ty| ast.types.proto_of(ast.types.desugar_top(ty).ty()))
            else {
                continue;
            };
            for &param in ast.types.params(proto) {
                ast.types.signature_type_exprs(param, &mut operands, &mut seen);
            }
            // The enclosing function's own exception specification and
            // default arguments are not part of its bare function type.
            // A nested function type in a parameter is walked above.
            if template.is_some() && !ast.decls.function(d).is_some_and(|f| f.spec.return_deduced())
            {
                ast.types.signature_type_exprs(proto.ret(), &mut operands, &mut seen);
            }
        }
        operands.retain(|&e| ast.exprs.get(e).deps().intersects(ExprDeps::TYPE_VALUE_INST));
        operands.extend(constraints);
        operands.sort_unstable();
        operands.dedup();
        let mut begins = FxHashMap::default();
        let spans = operands.into_iter().filter_map(|e| {
            let begin = ast.begin_loc_memo(e, &mut begins);
            let end = ast.end_loc(e);
            (begin.is_valid() && end.is_valid()).then(|| (Span::new(begin, end.with_offset(1)), ()))
        });
        Self {
            expressions: Positions::new(sm, spans),
            lambda_bodies: Positions::new(sm, lambda_bodies),
        }
    }

    pub(super) fn contains(&self, sm: &SourceManager, at: Loc) -> bool {
        self.expressions.at(sm, at).any(|(root, ())| {
            // An enclosing function or lambda body can contain a nested
            // lambda's signature. Exclude only a body inside this operand.
            !self.lambda_bodies.at(sm, at).any(|(body, ())| contains(sm, root, body.lo))
        })
    }
}

fn head_expressions(
    ast: &Ast,
    params: TemplateParamListId,
    seen: &mut FxHashSet<TypeId>,
    operands: &mut Vec<ExprId>,
    constraints: &mut Vec<ExprId>,
) {
    let params = ast.templates.param_list(params);
    constraints.extend(params.requires);
    for p in ast.lists.iter::<kiln_ast::DeclId>(params.params) {
        if let Some(info) = ast.template_parm(p) {
            if let Some(mut constraint) = info.constraint {
                let node = ast.exprs.get(constraint);
                if node.kind() == ExprKind::CXXFoldExpr
                    && let Some(pattern) = ExprId::try_new(node.a())
                {
                    constraint = pattern;
                }
                // A type-constraint names its concept by declaration.
                // Its explicit arguments can still carry expressions.
                ast.expr_written_exprs(constraint, operands);
            }
            if let Some(inner) = info.params {
                head_expressions(ast, inner, seen, operands, constraints);
            }
        }
        let decl = ast.decls.get(p);
        if decl.kind() == DeclKind::NonTypeTemplateParm
            && let Some(ty) = decl.ty()
        {
            ast.types.signature_type_exprs(ty, operands, seen);
        }
    }
}
