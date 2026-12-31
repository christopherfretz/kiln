//! WP-6919: which dependent nodes the outcome digest refuses (spec/sema.md
//! "Outcome digest", the reason `ErrorNode`), on trees made by hand: no
//! valid program is known that leaves such a node in an instantiated body.

mod conv_common;

use conv_common::{L, fn_type, int_lit, name, with_sema};
use kiln_abi::emission::EmissionOpts;
use kiln_abi::mangle::ReflectionMangling;
use kiln_abi::startup::StaticDestructors;
use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits, FnSpec, VarSpec};
use kiln_ast::expr::{BinaryOp, CastKind, ExprDeps, ExprFlags, NonOdrUse, ValueCategory};
use kiln_ast::lambda::{CaptureKind, LambdaCapture, LambdaData};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::visibility::VisibilityOptions;
use kiln_ast::{DeclHead, DeclId, ExprId, QualType};
use kiln_sema::Sema;
use kiln_sema::outcome::{OutcomeConfig, OutcomeMap, RowState, UnknownReason, unit_outcome};
use kiln_source::SourceManager;

/// The row of `int f() { int v; return <value> + 1; }`, where `value` gets
/// `v`, declared with `flags`.
fn row_of_f(
    flags: DeclFlags,
    value: impl FnOnce(&mut Sema<'_, '_>, DeclId) -> ExprId,
) -> (ExprDeps, RowState) {
    with_sema(|s, _| {
        let ty = fn_type(s, QualType::INT, &[]);
        let h = DeclHead::new(s.ast.tu, name(s, "f"), L);
        let f = s.ast.builder().function(h, DeclKind::Function, ty, FnSpec::new(), None);
        let h = DeclHead::new(f, name(s, "v"), L).flags(flags);
        let v = s.ast.builder().var(h, QualType::INT, VarSpec::new(), None);
        let value = value(s, v);
        let one = int_lit(s, QualType::INT, 1);
        let mut b = s.ast.builder();
        let sum = b.binary(BinaryOp::Add, value, one, QualType::INT, L);
        let stmts = [b.decl_stmt(&[v], L), b.return_stmt(Some(sum), None, L)];
        let body = b.compound(&stmts, L, L);
        b.set_body(f, body).unwrap();
        let deps = s.ast.exprs.get(sum).deps();
        let sm = SourceManager::new();
        let out = unit_outcome(&s.ast, &sm, &plain(), OutcomeMap::Identity);
        let mut rows = out.rows.values().filter(|r| r.decl == f);
        let row = rows.next().expect("a row of f");
        (deps, row.state)
    })
}

fn plain() -> OutcomeConfig {
    OutcomeConfig {
        literal_table: false,
        reflection_mangling: ReflectionMangling::default(),
        node_places: false,
        ordered_pragmas: false,
        visibility: VisibilityOptions::default(),
        emission: EmissionOpts::default(),
        static_destructors: StaticDestructors::default(),
    }
}

/// The value of `v`.
fn load(s: &mut Sema<'_, '_>, v: DeclId) -> ExprId {
    let mut b = s.ast.builder();
    let r = b.decl_ref(v, QualType::INT, L, None, NonOdrUse::None, ExprFlags::NONE);
    b.implicit_cast(CastKind::LValueToRValue, r, QualType::INT, ValueCategory::PRValue)
}

/// An error that has the value of `v` as its operand.
fn recovery(s: &mut Sema<'_, '_>, v: DeclId) -> ExprId {
    let child = load(s, v);
    s.ast.builder().recovery(Some(QualType::INT), ValueCategory::PRValue, &[child], L)
}

/// A reference to `v` with a dependent type.
fn dependent(s: &mut Sema<'_, '_>, v: DeclId) -> ExprId {
    let ty = QualType::DEPENDENT;
    s.ast.builder().decl_ref(v, ty, L, None, NonOdrUse::None, ExprFlags::NONE)
}

#[test]
fn outcome_of_a_body_without_a_dependent_node_is_a_digest() {
    let (deps, state) = row_of_f(DeclFlags::empty(), load);
    assert_eq!(deps, ExprDeps::NONE);
    assert!(matches!(state, RowState::Digest(_)), "{state:?}");
}

/// A reference to a variable of a template that substitution should have
/// replaced has only the mark `LOCAL`, as a reference to an init-capture
/// has. It is no init-capture.
#[test]
fn outcome_refuses_a_reference_to_a_variable_of_a_template() {
    let (deps, state) = row_of_f(DeclFlags::DEPENDENT_CTX, load);
    assert_eq!(deps, ExprDeps::LOCAL);
    assert_eq!(state, RowState::Unknown(UnknownReason::ErrorNode));
}

/// Every other dependence is refused, and so is an error, also beside the
/// mark `LOCAL`.
#[test]
fn outcome_refuses_dependent_nodes_and_errors() {
    for flags in [DeclFlags::empty(), DeclFlags::DEPENDENT_CTX] {
        let (deps, state) = row_of_f(flags, recovery);
        assert!(deps.contains(ExprDeps::ERROR), "{deps:?}");
        assert_eq!(state, RowState::Unknown(UnknownReason::ErrorNode));
        let (deps, state) = row_of_f(flags, dependent);
        assert!(deps.contains(ExprDeps::INSTANTIATION), "{deps:?}");
        assert_eq!(state, RowState::Unknown(UnknownReason::ErrorNode));
    }
}

/// The row that holds the call operator's body in
/// `void f() { [m = 1] { int k; return <value>; }; }`, where `value` gets
/// `m` and `k`: the operator's own, or that of `f` when a closure is a part
/// of its function's row. `m` is marked as in a generic lambda, `k` has
/// `flags`.
fn row_of_call_operator(
    flags: DeclFlags,
    value: impl FnOnce(&mut Sema<'_, '_>, DeclId, DeclId) -> ExprId,
) -> (ExprDeps, RowState) {
    with_sema(|s, _| {
        let ty = fn_type(s, QualType::VOID, &[]);
        let h = DeclHead::new(s.ast.tu, name(s, "f"), L);
        let outer = s.ast.builder().function(h, DeclKind::Function, ty, FnSpec::new(), None);
        let h = DeclHead::new(outer, DeclName::EMPTY, L);
        let closure = s.ast.builder().closure_record(h, false);
        let lambda = s.ast.exprs.lambdas.push(LambdaData::new(closure, L));
        s.ast.decls.set_closure(closure, lambda);
        s.ast.builder().begin_record_definition(closure).unwrap();
        let ty = fn_type(s, QualType::INT, &[]);
        let h = DeclHead::new(closure, DeclName::operator(OverloadedOperator::Call), L);
        let op = s.ast.builder().function(h, DeclKind::CXXMethod, ty, FnSpec::new(), None);
        let mut variable = |n: &str, flags: DeclFlags| {
            let h = DeclHead::new(op, name(s, n), L).flags(flags);
            s.ast.builder().var(h, QualType::INT, VarSpec::new(), None)
        };
        let (capture, local) = (variable("m", DeclFlags::DEPENDENT_CTX), variable("k", flags));
        let one = int_lit(s, QualType::INT, 1);
        let mut b = s.ast.builder();
        let field = b.field(DeclHead::new(closure, DeclName::EMPTY, L), QualType::INT, None, 0);
        let inits = b.list(&[one]);
        let data = s.ast.exprs.lambdas.get_mut(lambda);
        data.call_op = Some(op);
        data.captures.push(LambdaCapture {
            kind: CaptureKind::ByCopy,
            var: Some(capture),
            field: Some(field),
            loc: L,
            ellipsis: L,
            implicit: false,
            init: true,
        });
        data.inits = Some(inits);
        // The members of a closure without a number have no key.
        data.mangling.number = 1;
        let value = value(s, capture, local);
        let deps = s.ast.exprs.get(value).deps();
        let mut b = s.ast.builder();
        let stmts = [b.decl_stmt(&[local], L), b.return_stmt(Some(value), None, L)];
        let body = b.compound(&stmts, L, L);
        b.set_body(op, body).unwrap();
        b.complete_record_definition(closure, DefinitionBits::LAMBDA);
        let ty = s.ast.decls.get(closure).ty().unwrap();
        let mut b = s.ast.builder();
        let expr = b.lambda_expr(lambda, ty, false, L, L);
        let stmts = [b.expr_stmt(expr)];
        let body = b.compound(&stmts, L, L);
        b.set_body(outer, body).unwrap();
        let sm = SourceManager::new();
        let out = unit_outcome(&s.ast, &sm, &plain(), OutcomeMap::Identity);
        let row_of = |d: DeclId| out.rows.values().find(|r| r.decl == d);
        let row = row_of(op).or_else(|| row_of(outer)).expect("a row that holds the body");
        (deps, row.state)
    })
}

/// In the call operator of a lambda with an init-capture, too, a reference
/// to a variable of the body that substitution should have replaced is
/// refused: the lambda has an init-capture, but the variable is none.
#[test]
fn outcome_refuses_a_marked_variable_of_a_call_operator_that_is_no_init_capture() {
    let error = RowState::Unknown(UnknownReason::ErrorNode);
    let (deps, state) = row_of_call_operator(DeclFlags::empty(), |s, m, _| load(s, m));
    assert_eq!(deps, ExprDeps::LOCAL);
    assert_ne!(state, error);
    let (deps, state) = row_of_call_operator(DeclFlags::empty(), |s, _, k| load(s, k));
    assert_eq!(deps, ExprDeps::NONE);
    assert!(matches!(state, RowState::Digest(_)), "{state:?}");
    let (deps, state) = row_of_call_operator(DeclFlags::DEPENDENT_CTX, |s, _, k| load(s, k));
    assert_eq!(deps, ExprDeps::LOCAL);
    assert_eq!(state, error);
}

/// An error and a dependent node are refused in a call operator as well,
/// also where they name the init-capture.
#[test]
fn outcome_refuses_dependent_nodes_and_errors_in_a_call_operator() {
    let error = RowState::Unknown(UnknownReason::ErrorNode);
    for init_capture in [true, false] {
        let (deps, state) = row_of_call_operator(DeclFlags::empty(), |s, m, k| {
            recovery(s, if init_capture { m } else { k })
        });
        assert!(deps.contains(ExprDeps::ERROR), "{deps:?}");
        assert_eq!(state, error);
        let (deps, state) = row_of_call_operator(DeclFlags::empty(), |s, m, k| {
            dependent(s, if init_capture { m } else { k })
        });
        assert!(deps.contains(ExprDeps::INSTANTIATION), "{deps:?}");
        assert_eq!(state, error);
    }
}

/// The options that a row is made under are in `config`: outcomes made under
/// two are not comparable.
#[test]
fn outcome_config_holds_the_options_of_the_queries() {
    with_sema(|s, _| {
        let sm = SourceManager::new();
        let config = |c: &OutcomeConfig| unit_outcome(&s.ast, &sm, c, OutcomeMap::Identity).config;
        let visibility = VisibilityOptions { inlines_hidden: true, ..VisibilityOptions::default() };
        let emission = EmissionOpts { clang_compat: 19, ..EmissionOpts::default() };
        for other in [
            OutcomeConfig { visibility, ..plain() },
            OutcomeConfig { emission, ..plain() },
            OutcomeConfig { static_destructors: StaticDestructors::None, ..plain() },
        ] {
            assert_ne!(config(&plain()), config(&other), "{other:?}");
        }
    });
}
