//! Cycle-safety and builtin-template unit tests for the iterative declaration
//! identity encoder (WP-5387).

use std::sync::Arc;

use kiln_ast::decl::{
    DeclFlags, DeclKind, DeclMisc, DefinitionBits, Members, NamespaceData, NewDecl, Payload,
    RecordData, Redecl, TagKind, TemplLink,
};
use kiln_ast::ids::ListId;
use kiln_ast::names::DeclName;
use kiln_ast::types::{ExcSpec, FuncInfo, TemplateArg, TemplateName, TypeContext};
use kiln_ast::{Ast, DeclHead, DeclId, QualType};
use kiln_source::symbol::Interner;
use kiln_source::{Loc, SourceManager};

use super::{
    IdentityCx, MAX_CLIENT_KEY_BYTES, MAX_CLIENT_WORK_QUEUE, MAX_CLIENT_WORK_STEPS,
    NamespaceRename, UnkeyableReason, Work, decl_identity_key, decl_identity_key_or_reason,
};

fn empty_ast() -> (Ast, SourceManager, Arc<Interner>) {
    let interner = Arc::new(Interner::new());
    let ast = Ast::new(Arc::clone(&interner), TypeContext::default());
    (ast, SourceManager::new(), interner)
}

#[test]
fn cyclic_namespace_parent_fails_closed() {
    let (mut ast, sm, interner) = empty_ast();
    let sym = interner.intern("loop_ns");
    let first_id = ast.decls.next_id();
    let second_id = DeclId::new(first_id.index() + 1);
    let grp_first = ast.redecls.new_group(first_id);
    let grp_second = ast.redecls.new_group(second_id);
    let ns_first = ast.decls.push(
        NewDecl {
            kind: DeclKind::Namespace,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym),
            ctx: Some(second_id),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::Namespace(NamespaceData {
            redecl: Redecl { prev: None, group: grp_first },
            members: Members::default(),
            flags: 0,
        }),
    );
    let ns_second = ast.decls.push(
        NewDecl {
            kind: DeclKind::Namespace,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym),
            ctx: Some(ns_first),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::Namespace(NamespaceData {
            redecl: Redecl { prev: None, group: grp_second },
            members: Members::default(),
            flags: 0,
        }),
    );
    assert_eq!(ns_first, first_id);
    assert_eq!(ns_second, second_id);
    assert!(decl_identity_key(&ast, &sm, ns_first, None).is_none());
    assert!(decl_identity_key(&ast, &sm, ns_second, None).is_none());
}

#[test]
fn cyclic_record_parent_fails_closed() {
    let (mut ast, sm, interner) = empty_ast();
    let sym_a = interner.intern("CycleA");
    let sym_b = interner.intern("CycleB");
    let first_id = ast.decls.next_id();
    let second_id = DeclId::new(first_id.index() + 1);
    let grp_first = ast.redecls.new_group(first_id);
    let grp_second = ast.redecls.new_group(second_id);
    let first = ast.decls.push(
        NewDecl {
            kind: DeclKind::CXXRecord,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym_a),
            ctx: Some(second_id),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::Record(RecordData {
            redecl: Redecl { prev: None, group: grp_first },
            members: Members::default(),
            bases: ListId::EMPTY,
            defn: DefinitionBits::empty(),
            templ: TemplLink::NONE,
            lambda: None,
            tag: TagKind::Struct,
        }),
    );
    let second = ast.decls.push(
        NewDecl {
            kind: DeclKind::CXXRecord,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym_b),
            ctx: Some(first),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::Record(RecordData {
            redecl: Redecl { prev: None, group: grp_second },
            members: Members::default(),
            bases: ListId::EMPTY,
            defn: DefinitionBits::empty(),
            templ: TemplLink::NONE,
            lambda: None,
            tag: TagKind::Struct,
        }),
    );
    assert_eq!(first, first_id);
    assert_eq!(second, second_id);
    assert!(decl_identity_key(&ast, &sm, first, None).is_none());
    assert!(decl_identity_key(&ast, &sm, second, None).is_none());
    // Active-path cycle detection must abort immediately rather than exhausting
    // the full work-step budget.
    let mut cx = IdentityCx::new(&ast, None, None);
    cx.work.push(Work::Ent { d: first, moved: None });
    assert!(cx.run().is_none());
    assert!(cx.steps < 64, "expected active-path cycle abort, took {} steps", cx.steps);
    assert_eq!(cx.why, None, "a cycle is no budget overrun");
    let why = decl_identity_key_or_reason(&ast, &sm, first, None);
    assert_eq!(why, Err(UnkeyableReason::Unsupported));
}

#[test]
fn output_byte_budget_fails_closed() {
    let (mut ast, sm, interner) = empty_ast();
    let tu = ast.tu;
    let within = interner.intern(&"a".repeat(MAX_CLIENT_KEY_BYTES - 128));
    let over = interner.intern(&"b".repeat(MAX_CLIENT_KEY_BYTES + 1));
    let ok_rec = ast.builder().record(
        DeclHead::new(tu, DeclName::ident(within), Loc::INVALID),
        TagKind::Struct,
        None,
    );
    let huge_rec = ast.builder().record(
        DeclHead::new(tu, DeclName::ident(over), Loc::INVALID),
        TagKind::Struct,
        None,
    );
    assert!(decl_identity_key(&ast, &sm, ok_rec, None).is_some());
    let mut cx = IdentityCx::new(&ast, None, None);
    cx.work.push(Work::Ent { d: huge_rec, moved: None });
    assert!(cx.run().is_none());
    assert!(cx.steps < 64, "expected byte-budget abort, took {} steps", cx.steps);
    assert!(cx.peak_work < 64, "expected byte-budget abort, peak_work={}", cx.peak_work);
    assert!(cx.out.len() > MAX_CLIENT_KEY_BYTES);
    assert_eq!(cx.why, Some(UnkeyableReason::OverBudget));
    let why = decl_identity_key_or_reason(&ast, &sm, huge_rec, None);
    assert_eq!(why, Err(UnkeyableReason::OverBudget));
}

#[test]
fn work_step_budget_fails_closed() {
    let (mut ast, _, _) = empty_ast();
    // Build a shallow ParenListExpr of 64 distinct chains of ConstantExprs so
    // peak queue stays well below MAX_CLIENT_WORK_QUEUE and output bytes stay
    // tiny, isolating MAX_CLIENT_WORK_STEPS from the byte and queue caps.
    let mut arms = Vec::with_capacity(64);
    for _ in 0..64 {
        let mut expr = ast.builder().bool_literal(QualType::BOOL, true, Loc::INVALID);
        for _ in 0..160 {
            expr = ast.builder().constant_expr(expr, None);
        }
        arms.push(expr);
    }
    let root = ast.builder().paren_list(&arms, Loc::INVALID, Loc::INVALID);
    let mut cx = IdentityCx::new(&ast, None, None);
    cx.work.push(Work::Expr(root));
    assert!(cx.run().is_none());
    assert!(
        cx.out.len() < 1024,
        "expected work-step abort before byte cap, got {} bytes",
        cx.out.len()
    );
    assert!(
        cx.peak_work < MAX_CLIENT_WORK_QUEUE,
        "expected work-step abort before queue cap, peak_work={}",
        cx.peak_work
    );
    assert!(cx.steps > MAX_CLIENT_WORK_STEPS);
    assert_eq!(cx.why, Some(UnkeyableReason::OverBudget));
}

#[test]
fn work_queue_budget_fails_closed() {
    let (mut ast, _, _) = empty_ast();
    let mut expr = ast.builder().bool_literal(QualType::BOOL, true, Loc::INVALID);
    // A single deep chain of ConstantExprs pushes one PopActive per level with
    // zero output bytes and far fewer steps than MAX_CLIENT_WORK_STEPS,
    // isolating MAX_CLIENT_WORK_QUEUE.
    for _ in 0..(MAX_CLIENT_WORK_QUEUE + 16) {
        expr = ast.builder().constant_expr(expr, None);
    }
    let mut cx = IdentityCx::new(&ast, None, None);
    cx.work.push(Work::Expr(expr));
    assert!(cx.run().is_none());
    assert!(cx.out.len() < 64, "expected queue abort before byte cap, got {} bytes", cx.out.len());
    assert!(
        cx.steps < MAX_CLIENT_WORK_STEPS,
        "expected queue abort before step cap, got {} steps",
        cx.steps
    );
    assert!(cx.peak_work > MAX_CLIENT_WORK_QUEUE);
    assert_eq!(cx.why, Some(UnkeyableReason::OverBudget));
}

#[test]
fn exponential_dags_hit_budget_deterministically() {
    let (mut ast, _, interner) = empty_ast();
    let tu = ast.tu;
    let p_sym = interner.intern("Pair");
    let p_decl = ast.builder().record(
        DeclHead::new(tu, DeclName::ident(p_sym), Loc::INVALID),
        TagKind::Struct,
        None,
    );
    let p_name = ast.types.template_name(TemplateName::Template(p_decl));

    for n in [20usize, 30] {
        // 1. Exponential function-pointer DAG: F0 = void(*)(int), Fk = void(*)(F{k-1}, F{k-1}).
        let f0_fn = ast.types.function(
            QualType::VOID,
            &[QualType::INT],
            FuncInfo::default(),
            ExcSpec::None,
        );
        let mut cur_fn = ast.types.pointer_to(f0_fn);
        for _ in 1..=n {
            let fn_ty = ast.types.function(
                QualType::VOID,
                &[cur_fn, cur_fn],
                FuncInfo::default(),
                ExcSpec::None,
            );
            cur_fn = ast.types.pointer_to(fn_ty);
        }
        let mut cx = IdentityCx::new(&ast, None, None);
        cx.work.push(Work::Ty(cur_fn));
        assert!(cx.run().is_none(), "fn-ptr DAG n={n} must abort on budget");
        assert!(
            cx.loop_iters < 2048,
            "fn-ptr DAG n={n} should abort in bounded linear iterations, took {}",
            cx.loop_iters
        );
        assert!(cx.out.len() <= MAX_CLIENT_KEY_BYTES);

        // 2. Exponential binary template-specialization DAG: T0 = Pair<int, int>, Tk = Pair<T{k-1}, T{k-1}>.
        let t0_args =
            ast.types.arg_list(&[TemplateArg::ty(QualType::INT), TemplateArg::ty(QualType::INT)]);
        let mut cur_pair = ast.types.template_specialization(p_name, t0_args, None, false);
        for _ in 1..=n {
            let args = ast.types.arg_list(&[TemplateArg::ty(cur_pair), TemplateArg::ty(cur_pair)]);
            cur_pair = ast.types.template_specialization(p_name, args, None, false);
        }
        let mut cx = IdentityCx::new(&ast, None, None);
        cx.work.push(Work::Ty(cur_pair));
        assert!(cx.run().is_none(), "Pair DAG n={n} must abort on budget");
        assert!(
            cx.loop_iters < 2048,
            "Pair DAG n={n} should abort in bounded linear iterations, took {}",
            cx.loop_iters
        );
        assert!(cx.out.len() <= MAX_CLIENT_KEY_BYTES);
    }
}

#[test]
fn standalone_builtin_templates_remain_unkeyable() {
    let (mut ast, sm, interner) = empty_ast();
    let tu = ast.tu;
    let mk_sym = interner.intern("__make_integer_seq");
    let tp_sym = interner.intern("__type_pack_element");
    let ct_sym = interner.intern("__builtin_common_type");
    let mk = ast.builder().builtin_template(
        tu,
        DeclName::ident(mk_sym),
        crate::templ::builtins::MAKE_INTEGER_SEQ,
    );
    let tp = ast.builder().builtin_template(
        tu,
        DeclName::ident(tp_sym),
        crate::templ::builtins::TYPE_PACK_ELEMENT,
    );
    let ct = ast.builder().builtin_template(
        tu,
        DeclName::ident(ct_sym),
        crate::templ::builtins::COMMON_TYPE,
    );

    let rename = NamespaceRename { from: &["legacy"], to: &["acme"] };
    assert!(decl_identity_key(&ast, &sm, mk, None).is_none());
    assert!(decl_identity_key(&ast, &sm, tp, None).is_none());
    assert!(decl_identity_key(&ast, &sm, ct, None).is_none());
    assert!(decl_identity_key(&ast, &sm, mk, Some(rename)).is_none());
    assert!(decl_identity_key(&ast, &sm, tp, Some(rename)).is_none());
    assert!(decl_identity_key(&ast, &sm, ct, Some(rename)).is_none());
}

#[test]
fn non_identity_decl_kinds_remain_unkeyable() {
    let (mut ast, sm, interner) = empty_ast();
    let sym = interner.intern("x");
    let tu = ast.tu;
    let empty = ast.decls.push(
        NewDecl {
            kind: DeclKind::Empty,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::EMPTY,
            ctx: Some(tu),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::None(0),
    );
    let label = ast.decls.push(
        NewDecl {
            kind: DeclKind::Label,
            flags: DeclFlags::empty(),
            misc: DeclMisc::new(),
            name: DeclName::ident(sym),
            ctx: Some(tu),
            loc: Loc::INVALID,
            ty: None,
        },
        Payload::None(0),
    );
    let anon_struct = ast.builder().record(
        DeclHead::new(tu, DeclName::EMPTY, Loc::INVALID),
        TagKind::Struct,
        None,
    );
    let bogus = DeclId::new(99_999);
    assert!(decl_identity_key(&ast, &sm, empty, None).is_none());
    assert!(decl_identity_key(&ast, &sm, label, None).is_none());
    assert!(decl_identity_key(&ast, &sm, anon_struct, None).is_none());
    assert!(decl_identity_key(&ast, &sm, bogus, None).is_none());

    // A deep non-cyclic chain of 80 nested namespaces must succeed.
    let mut cur = tu;
    for i in 0..80 {
        let s = interner.intern(&format!("ns_{i}"));
        cur = ast.builder().namespace(
            DeclHead::new(cur, DeclName::ident(s), Loc::INVALID),
            false,
            None,
        );
    }
    let leaf = ast.builder().record(
        DeclHead::new(cur, DeclName::ident(sym), Loc::INVALID),
        TagKind::Struct,
        None,
    );
    assert!(decl_identity_key(&ast, &sm, leaf, None).is_some());
    // An unnamed builtin template still fails closed.
    let unnamed_bt = ast.builder().builtin_template(
        tu,
        DeclName::EMPTY,
        crate::templ::builtins::MAKE_INTEGER_SEQ,
    );
    assert!(decl_identity_key(&ast, &sm, unnamed_bt, None).is_none());
}

/// Exercise the work stack directly so the test can distinguish a short
/// walk from one that ends only when the encoder runs out of budget.
fn unit_walk(ast: &Ast, root: Work) -> Result<Vec<u8>, UnkeyableReason> {
    let index = crate::outcome::Ordinals::default();
    let mut cx = IdentityCx::new(ast, None, None);
    cx.unit_scope = Some(&index);
    cx.work.push(root);
    let done = cx.run();
    assert!(cx.steps < 64, "unexpectedly long walk: {} steps", cx.steps);
    done.map(|()| cx.out).ok_or_else(|| cx.why.unwrap_or(UnkeyableReason::Unsupported))
}

/// The variable's type names the class, but its key never visits the
/// type. The class can therefore use the first variable's key even
/// when both declarators name that same class.
#[test]
fn the_key_of_an_unnamed_class_stops_at_its_first_variable() {
    let (mut ast, sm, symbols) = empty_ast();
    let tu = ast.tu;
    let mut make = |first: &str, second: &str| {
        let h = DeclHead::new(tu, DeclName::EMPTY, Loc::INVALID);
        let tag = ast.builder().record(h, TagKind::Struct, None);
        let ty = ast.decls.get(tag).ty().unwrap();
        let mut variable = |name: &str| {
            let h = DeclHead::new(tu, DeclName::ident(symbols.intern(name)), Loc::INVALID);
            ast.builder().var(h, ty, kiln_ast::decl::VarSpec::default(), None)
        };
        let a = variable(first);
        let b = variable(second);
        (tag, ty, a, b)
    };
    let (left, ty, a, b) = make("a", "b");
    let (right, _, c, _) = make("c", "d");
    assert_eq!(super::unit::first_variable(&ast, left), Some(a));
    assert_eq!(super::unit::first_variable(&ast, right), Some(c));
    let key = |d| unit_walk(&ast, Work::Ent { d, moved: None }).unwrap();
    assert_ne!(key(left), key(right));
    assert_ne!(key(left), key(a));
    assert_ne!(key(a), key(b));
    assert!(unit_walk(&ast, Work::Ty(ty)).is_ok());
    assert_eq!(
        decl_identity_key_or_reason(&ast, &sm, left, None),
        Err(UnkeyableReason::UnnamedClass)
    );
}

/// In `struct R {}; enum : int {}; R obj;` the next variable does
/// not declare the enum. Its name cannot give the enum a unit key.
#[test]
fn a_separate_declaration_cannot_supply_a_missing_declarator() {
    let (mut ast, _, symbols) = empty_ast();
    let tu = ast.tu;
    let name = |s| DeclHead::new(tu, DeclName::ident(symbols.intern(s)), Loc::INVALID);
    let record = ast.builder().record(name("R"), TagKind::Struct, None);
    let ty = ast.decls.get(record).ty().unwrap();
    let h = DeclHead::new(tu, DeclName::EMPTY, Loc::INVALID);
    let tag = ast.builder().enumeration(h, 0, None, None);
    ast.builder().var(name("obj"), ty, kiln_ast::decl::VarSpec::default(), None);
    assert_eq!(
        unit_walk(&ast, Work::Ent { d: tag, moved: None }),
        Err(UnkeyableReason::UnnamedClass)
    );
}
