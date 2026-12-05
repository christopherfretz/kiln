//! WP-4544: normalized expression flag evidence and Itanium call spelling.

mod scratch;

use kiln_abi::call_spelling_uses_dependent_lookup;
use kiln_abi::mangle::{AnonIds, mangle_decl};
use kiln_ast::Ast;
use kiln_ast::expr::{ExprFlags, ExprKind};
use kiln_ast::ids::{DeclId, ExprId, StmtId};
use kiln_ast::roles::expr_roles;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const SOURCE: &str = include_str!("../../../tests/mangle/call_lookup_flags.cpp");

fn function(ast: &Ast, name: &str, instance: bool) -> DeclId {
    let symbol = ast.symbols().get(name).unwrap();
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).name().as_ident() == Some(symbol)
                && ast.decls.function(d).is_some_and(|f| f.body.is_some())
                && ast.spec_info(d).is_some() == instance
        })
        .unwrap_or_else(|| panic!("missing function {name} (instance={instance})"))
}

fn returned_call(ast: &Ast, function: DeclId) -> ExprId {
    let body = ast.decls.function(function).unwrap().body.unwrap();
    let ret = ast.lists.iter::<StmtId>(ast.stmts.compound_body(body)).next().unwrap();
    only_call(ast, ast.stmts.return_value(ret).unwrap())
}

fn only_call(ast: &Ast, root: ExprId) -> ExprId {
    let mut pending = vec![root];
    let mut call = None;
    while let Some(e) = pending.pop() {
        if ast.exprs.get(e).kind() == ExprKind::CallExpr {
            assert!(call.replace(e).is_none());
        }
        pending.extend(ast.exprs.children(e, &ast.lists));
    }
    call.expect("expected a call")
}

fn check_dependent_calls(ast: &Ast, qualified: bool, compat: u32) {
    // Clang 19 and 22 emit these exact symbols for both spellings.
    let callee = if qualified { "L_Z3depiE" } else { "3dep" };
    for (name, prefix, argument) in [
        ("constrained", "_ZN1DI5EmptyE11constrainedIiEEiv", "sr1DE1n"),
        ("partial", "_ZN1PIP5EmptyE7partialIiEEiv", "sr1PIPT_EE1n"),
    ] {
        let pattern = function(ast, name, false);
        let instance = function(ast, name, true);
        let constraint = *ast.templates.trailing_requires.get(pattern).unwrap();
        let call = only_call(ast, constraint);
        for owner in [Some(pattern), Some(instance), None] {
            assert_eq!(
                call_spelling_uses_dependent_lookup(ast, call, owner, compat),
                !qualified,
                "{name} constraint with owner {owner:?}"
            );
        }
        assert!(!call_spelling_uses_dependent_lookup(
            ast,
            returned_call(ast, instance),
            Some(instance),
            compat
        ));
        assert_eq!(
            mangle_decl(ast, &mut AnonIds::new().with_clang_compat(compat), instance),
            format!("{prefix}Qgtcl{callee}{argument}ELi0E")
        );
    }
}

#[test]
fn expression_flags_follow_the_call_spelling_used_by_the_mangler() {
    let dir = scratch::scratch("call-lookup-flags");
    let input = dir.join("test.cpp");
    std::fs::write(&input, SOURCE).unwrap();
    for compat in [19, 22] {
        for qualified in [false, true] {
            let mut args = vec![
                "-std=c++23".to_owned(),
                format!("-fclang-compat={compat}"),
                "-fsyntax-only".to_owned(),
                input.to_str().unwrap().to_owned(),
            ];
            if qualified {
                args.push("-DQUALIFIED".to_owned());
            }
            let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |unit| {
                let ast = unit.ast;
                let ordinary = function(ast, "ordinary", false);
                let ordinary_pattern = function(ast, "ordinary_template", false);
                let ordinary_instance = function(ast, "ordinary_template", true);
                let plain_callee = function(ast, "f", false);
                let roles = expr_roles(ExprKind::CallExpr).flag_roles;
                for owner in [ordinary, ordinary_pattern, ordinary_instance] {
                    let call = returned_call(ast, owner);
                    let node = ast.exprs.get(call);
                    let mut target = ast.exprs.callee(call);
                    while ast.exprs.get(target).kind() == ExprKind::ImplicitCastExpr {
                        target = ast.exprs.operand(target);
                    }
                    assert_eq!(ast.first(ast.exprs.decl(target)), plain_callee);
                    assert_eq!(node.raw_bits() & roles.semantic, 0);
                    assert!(!call_spelling_uses_dependent_lookup(ast, call, Some(owner), compat));
                }
                let ordinary_call = returned_call(ast, ordinary);
                assert_eq!(
                    ast.exprs.get(ordinary_call).has(ExprFlags::DEPENDENT_CALLEE_LOOKUP),
                    !qualified
                );
                assert_eq!(
                    mangle_decl(ast, &mut AnonIds::new().with_clang_compat(compat), ordinary),
                    "_Z8ordinaryv"
                );
                assert_eq!(
                    mangle_decl(
                        ast,
                        &mut AnonIds::new().with_clang_compat(compat),
                        ordinary_instance
                    ),
                    "_Z17ordinary_templateIiEiv"
                );

                let constrained_pattern = function(ast, "ordinary_constraint", false);
                let constrained_instance = function(ast, "ordinary_constraint", true);
                let constraint = *ast.templates.trailing_requires.get(constrained_pattern).unwrap();
                let call = only_call(ast, constraint);
                assert!(!call_spelling_uses_dependent_lookup(
                    ast,
                    call,
                    Some(constrained_instance),
                    compat
                ));
                assert_eq!(
                    call_spelling_uses_dependent_lookup(ast, call, None, compat),
                    !qualified,
                    "unknown owner preserves the flagged ordinary callee spelling"
                );
                assert!(!call_spelling_uses_dependent_lookup(ast, constraint, None, compat));
                assert_eq!(
                    mangle_decl(
                        ast,
                        &mut AnonIds::new().with_clang_compat(compat),
                        constrained_instance
                    ),
                    "_Z19ordinary_constraintIiEivQgtclL_Z1fvEELi0E"
                );

                check_dependent_calls(ast, qualified, compat);
            })
            .unwrap();
            assert_eq!(report.errors, 0, "{:?}", report.first_error);
            assert_eq!(report.value, Some(()));
        }
    }
}
