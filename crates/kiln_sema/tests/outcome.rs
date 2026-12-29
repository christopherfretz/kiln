//! WP-6919: which dependent nodes the outcome digest refuses (spec/sema.md
//! "Outcome digest", the reason `ErrorNode`), on trees made by hand: no
//! valid program is known that leaves such a node in an instantiated body.

mod conv_common;

use conv_common::{L, fn_type, int_lit, name, with_sema};
use kiln_abi::emission::EmissionOpts;
use kiln_abi::startup::StaticDestructors;
use kiln_ast::decl::{DeclFlags, DeclKind, FnSpec, VarSpec};
use kiln_ast::expr::{BinaryOp, CastKind, ExprDeps, ExprFlags, NonOdrUse, ValueCategory};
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
    let recovery = |s: &mut Sema<'_, '_>, v: DeclId| {
        let child = load(s, v);
        s.ast.builder().recovery(Some(QualType::INT), ValueCategory::PRValue, &[child], L)
    };
    let dependent = |s: &mut Sema<'_, '_>, v: DeclId| {
        let ty = QualType::DEPENDENT;
        s.ast.builder().decl_ref(v, ty, L, None, NonOdrUse::None, ExprFlags::NONE)
    };
    for flags in [DeclFlags::empty(), DeclFlags::DEPENDENT_CTX] {
        let (deps, state) = row_of_f(flags, recovery);
        assert!(deps.contains(ExprDeps::ERROR), "{deps:?}");
        assert_eq!(state, RowState::Unknown(UnknownReason::ErrorNode));
        let (deps, state) = row_of_f(flags, dependent);
        assert!(deps.contains(ExprDeps::INSTANTIATION), "{deps:?}");
        assert_eq!(state, RowState::Unknown(UnknownReason::ErrorNode));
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
