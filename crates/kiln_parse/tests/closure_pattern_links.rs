//! Pattern-origin links (`Ast::instantiated_from`, spec/ast.md §8.2,
//! WP-5495) for closure types and their members instantiated from templates:
//! closure `CXXRecord`, call operator (and its `FunctionTemplate` for a
//! generic lambda), conversion function to function pointer (and its
//! template), static invoker `__invoke` (and its template), capture fields,
//! and init-capture variables. Links live in the sparse `instantiated_from`
//! map, leaving `TemplLink` / `member_spec_info` untouched so closure
//! members are never treated as class-template member specializations.
//! Reduced from real code (a tooling client walks instantiations back to
//! their written patterns).

use std::sync::Arc;

use kiln_ast::decl::{DeclFlags, DeclKind, TemplLinkKind};
use kiln_ast::ids::LambdaId;
use kiln_ast::templates::SpecKind;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse_with(
    src: &str,
    std: Std,
    configure: impl FnOnce(&mut ParseOptions),
) -> (SourceManager, Ast) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let mut opts = ParseOptions { std, ..ParseOptions::default() };
    configure(&mut opts);
    let target = Target::for_arch(Arch::AArch64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    drop(engine);
    let errors: Vec<String> =
        sink.take().iter().filter(|d| d.level >= Level::Error).map(|d| d.message.clone()).collect();
    assert!(errors.is_empty(), "{errors:?}\n{src}");
    (sm, tu.ast)
}

fn parse(src: &str) -> (SourceManager, Ast) {
    parse_with(src, Std::Cxx20, |_| {})
}

fn lc(sm: &SourceManager, ast: &Ast, d: DeclId) -> (u32, u32) {
    let p = sm.line_col(ast.decls.get(d).loc()).expect("valid loc");
    (p.line, p.col)
}

fn is_written_pattern(ast: &Ast, d: DeclId) -> bool {
    ast.instantiated_from(d).is_none() && ast.spec_info(d).is_none()
}

/// Walks `Ast::instantiated_from` to the written origin, returning all hops
/// (excluding `start`).
fn walk_instantiated_from(ast: &Ast, start: DeclId) -> Vec<DeclId> {
    let mut hops = Vec::new();
    let mut cur = start;
    for _ in 0..16 {
        let Some(p) = ast.instantiated_from(cur) else { break };
        assert_ne!(p, cur, "self-loop on {cur:?}");
        hops.push(p);
        cur = p;
    }
    hops
}

/// Walks from a specialization `spec` via `spec_info(spec).template` then
/// `Ast::instantiated_from` hops to the written template declaration.
fn walk_spec_template(ast: &Ast, spec: DeclId) -> Vec<DeclId> {
    let (_, info) = ast.spec_info(spec).expect("specialization");
    let mut hops = vec![info.template];
    hops.extend(walk_instantiated_from(ast, info.template));
    hops
}

fn all_closures(ast: &Ast) -> Vec<(LambdaId, DeclId)> {
    (1..=ast.exprs.lambdas.len())
        .map(|i| {
            let l = LambdaId::new(u32::try_from(i).unwrap());
            (l, ast.exprs.lambdas.get(l).closure)
        })
        .collect()
}

fn closure_conv(ast: &Ast, closure: DeclId) -> Option<(DeclId, Option<DeclId>)> {
    ast.members(ast.first(closure)).find_map(|m| match ast.decls.get(m).kind() {
        DeclKind::CXXConversion => Some((m, None)),
        DeclKind::FunctionTemplate => {
            let p = ast.template_info(m)?.pattern?;
            (ast.decls.get(p).kind() == DeclKind::CXXConversion).then_some((p, Some(m)))
        }
        _ => None,
    })
}

fn assert_no_member_spec_on_closure(ast: &Ast, closure: DeclId) {
    assert!(ast.member_spec_info(closure).is_none());
    assert!(ast.spec_info(closure).is_none());
    assert!(!matches!(
        ast.templ_link(closure).get(),
        Some((TemplLinkKind::MemberOfSpecialization, _))
    ));
    for m in ast.members(ast.first(closure)) {
        assert!(ast.member_spec_info(m).is_none(), "member {m:?} must not have MemberSpecInfo");
        assert!(
            !matches!(ast.templ_link(m).get(), Some((TemplLinkKind::MemberOfSpecialization, _))),
            "member {m:?} must not have MemberOfSpecialization"
        );
        if ast.decls.get(m).kind() == DeclKind::FunctionTemplate
            && let Some(p) = ast.template_info(m).and_then(|i| i.pattern)
        {
            assert!(ast.member_spec_info(p).is_none());
        }
    }
}

#[test]
fn generic_lambda_in_fn_template_with_and_without_pack() {
    let src = "\
template <class... T> int each(int a) {
  return [](auto v) { return int(sizeof...(T)) + int(v); }(a);
}
template <class T> int each1(T a) {
  return [](auto v) { return int(sizeof(T)) + int(v); }(a);
}
int ua() { return each<int, long>(1) + each1<int>(2); }
";
    let (sm, ast) = parse(src);
    let closures = all_closures(&ast);
    assert_eq!(closures.len(), 4);

    for (pat_idx, inst_idx, expected_lc) in [(0, 2, (2, 10)), (1, 3, (5, 10))] {
        let (pl, pc) = closures[pat_idx];
        let (il, ic) = closures[inst_idx];
        assert_eq!(lc(&sm, &ast, pc), expected_lc);
        assert!(is_written_pattern(&ast, pc));
        assert_no_member_spec_on_closure(&ast, ic);

        // Closure CXXRecord links to written pattern closure.
        assert_eq!(ast.instantiated_from(ic), Some(pc));
        assert_eq!(lc(&sm, &ast, ast.instantiated_from(ic).unwrap()), expected_lc);

        // Generic call operator pattern + FunctionTemplate + specialization.
        let p_op = ast.exprs.lambdas.get(pl).call_op.unwrap();
        let i_op = ast.exprs.lambdas.get(il).call_op.unwrap();
        let p_tmpl = ast.described_template(p_op).unwrap();
        let i_tmpl = ast.described_template(i_op).unwrap();
        assert_eq!(ast.instantiated_from(i_op), Some(p_op));
        assert_eq!(ast.instantiated_from(i_tmpl), Some(p_tmpl));
        assert!(is_written_pattern(&ast, p_op));
        assert!(is_written_pattern(&ast, p_tmpl));

        let specs = ast.templates.specs_of(ast.first(i_tmpl));
        assert_eq!(specs.len(), 1);
        let spec = specs[0];
        let tmpl_walk = walk_spec_template(&ast, spec);
        assert_eq!(tmpl_walk, vec![i_tmpl, p_tmpl]);
        assert_eq!(lc(&sm, &ast, *tmpl_walk.last().unwrap()), expected_lc);

        let fn_walk = walk_instantiated_from(&ast, spec);
        assert_eq!(fn_walk, vec![i_op, p_op]);
        assert_eq!(lc(&sm, &ast, *fn_walk.last().unwrap()), expected_lc);

        // Generic conversion function + template & static invoker + template.
        let (p_conv, p_ct) = closure_conv(&ast, pc).unwrap();
        let (i_conv, i_ct) = closure_conv(&ast, ic).unwrap();
        assert_eq!(ast.instantiated_from(i_conv), Some(p_conv));
        assert_eq!(ast.instantiated_from(i_ct.unwrap()), p_ct);

        let p_inv = ast.closure_invoker(pc).unwrap();
        let i_inv = ast.closure_invoker(ic).unwrap();
        assert_eq!(ast.instantiated_from(i_inv), Some(p_inv));
        assert_eq!(
            ast.instantiated_from(ast.described_template(i_inv).unwrap()),
            ast.described_template(p_inv)
        );
    }
}

#[test]
fn nongeneric_lambda_conv_invoker_captures_and_this() {
    let src = "\
template <class T> int f(T a, int b) {
  auto l1 = [](T x) { return int(x); };
  int (*fp)(T) = l1;
  auto l2 = [a, &b, z = a + 1](int y) { return int(a) + b + int(z) + y; };
  return fp(a) + l2(1);
}
template <class T> struct S {
  T v;
  int m() { return [this](int x) { return int(this->v) + x; }(1); }
};
int u() { S<int> s{2}; return f<int>(1, 2) + s.m(); }
";
    let (sm, ast) = parse(src);
    let closures = all_closures(&ast);
    assert_eq!(closures.len(), 6);

    // l1 (pattern 0 -> inst 3): call op, conversion fn, static invoker.
    let (pl1, pc1) = closures[0];
    let (il1, ic1) = closures[3];
    assert_eq!(lc(&sm, &ast, pc1), (2, 13));
    assert_no_member_spec_on_closure(&ast, ic1);
    assert_eq!(ast.instantiated_from(ic1), Some(pc1));
    assert_eq!(
        ast.instantiated_from(ast.exprs.lambdas.get(il1).call_op.unwrap()),
        ast.exprs.lambdas.get(pl1).call_op
    );
    let (p_conv, p_ct) = closure_conv(&ast, pc1).unwrap();
    let (i_conv, i_ct) = closure_conv(&ast, ic1).unwrap();
    assert!(p_ct.is_none() && i_ct.is_none());
    assert_eq!(ast.instantiated_from(i_conv), Some(p_conv));
    assert_eq!(lc(&sm, &ast, p_conv), (2, 13));
    let p_inv = ast.closure_invoker(pc1).unwrap();
    let i_inv = ast.closure_invoker(ic1).unwrap();
    assert_eq!(ast.instantiated_from(i_inv), Some(p_inv));
    assert_eq!(lc(&sm, &ast, p_inv), (2, 13));

    // l2 (pattern 1 -> inst 4): by-value, by-ref, init-capture fields + init-capture var.
    let (pl2, pc2) = closures[1];
    let (il2, ic2) = closures[4];
    assert_eq!(lc(&sm, &ast, pc2), (4, 13));
    assert_no_member_spec_on_closure(&ast, ic2);
    assert_eq!(ast.instantiated_from(ic2), Some(pc2));
    assert_eq!(
        ast.instantiated_from(ast.exprs.lambdas.get(il2).call_op.unwrap()),
        ast.exprs.lambdas.get(pl2).call_op
    );
    let pcaps = &ast.exprs.lambdas.get(pl2).captures;
    let icaps = &ast.exprs.lambdas.get(il2).captures;
    assert_eq!(pcaps.len(), 3);
    assert_eq!(icaps.len(), 3);
    for (idx, exp_col) in [(0, 14), (1, 18), (2, 21)] {
        let pf = pcaps[idx].field.unwrap();
        let nf = icaps[idx].field.unwrap();
        assert_eq!(ast.instantiated_from(nf), Some(pf));
        assert_eq!(lc(&sm, &ast, pf), (4, exp_col));
    }
    // Init-capture VarDecl `z` also links to its pattern VarDecl.
    assert_eq!(ast.instantiated_from(icaps[2].var.unwrap()), pcaps[2].var);
    assert_eq!(lc(&sm, &ast, pcaps[2].var.unwrap()), (4, 21));

    // S<int>::m() `this` capture (pattern 2 -> inst 5).
    let (pl3, pc3) = closures[2];
    let (il3, ic3) = closures[5];
    assert_eq!(lc(&sm, &ast, pc3), (9, 20));
    assert_no_member_spec_on_closure(&ast, ic3);
    assert_eq!(ast.instantiated_from(ic3), Some(pc3));
    let pf_this = ast.exprs.lambdas.get(pl3).this_capture().unwrap().field.unwrap();
    let nf_this = ast.exprs.lambdas.get(il3).this_capture().unwrap().field.unwrap();
    assert_eq!(ast.instantiated_from(nf_this), Some(pf_this));
    assert_eq!(lc(&sm, &ast, pf_this), (9, 21));
}

#[test]
fn implicit_and_pack_captures() {
    let src = "\
template <class... Ts> int pack_caps(Ts... ts) {
  auto l1 = [ts...](int x) { return (int(ts) + ... + x); };
  auto l2 = [...xs = ts + 1](int x) { return (int(xs) + ... + x); };
  int k = 7;
  auto l3 = [=](int x) { return (int(ts) + ... + (k + x)); };
  return l1(1) + l2(2) + l3(3);
}
int u() { return pack_caps(10, 20); }
";
    let (sm, ast) = parse(src);
    let closures = all_closures(&ast);
    assert_eq!(closures.len(), 6);

    // Simple capture pack `ts...`: 2 instantiated fields -> 1 pattern capture field.
    let (pl1, pc1) = closures[0];
    let (il1, ic1) = closures[3];
    assert_eq!(ast.instantiated_from(ic1), Some(pc1));
    let pf1 = ast.exprs.lambdas.get(pl1).captures[0].field.unwrap();
    let icaps1 = &ast.exprs.lambdas.get(il1).captures;
    assert_eq!(icaps1.len(), 2);
    for c in icaps1 {
        assert_eq!(ast.instantiated_from(c.field.unwrap()), Some(pf1));
        assert_eq!(lc(&sm, &ast, pf1), (2, 14));
    }

    // Init-capture pack `...xs = ts + 1`: 2 instantiated fields & vars -> 1 pattern field & var.
    let (pl2, pc2) = closures[1];
    let (il2, ic2) = closures[4];
    assert_eq!(ast.instantiated_from(ic2), Some(pc2));
    let pcap2 = &ast.exprs.lambdas.get(pl2).captures[0];
    let icaps2 = &ast.exprs.lambdas.get(il2).captures;
    assert_eq!(icaps2.len(), 2);
    for c in icaps2 {
        assert_eq!(ast.instantiated_from(c.field.unwrap()), pcap2.field);
        assert_eq!(ast.instantiated_from(c.var.unwrap()), pcap2.var);
    }

    // Implicit capture `[=]`: `k` (and `ts...` elements) link back to pattern capture fields.
    let (pl3, pc3) = closures[2];
    let (il3, ic3) = closures[5];
    assert_eq!(ast.instantiated_from(ic3), Some(pc3));
    let pcaps3 = &ast.exprs.lambdas.get(pl3).captures;
    let icaps3 = &ast.exprs.lambdas.get(il3).captures;
    assert!(icaps3.len() >= 3);
    for c in icaps3 {
        let nf = c.field.unwrap();
        let pf = ast.instantiated_from(nf).expect("implicit capture field linked");
        assert!(pcaps3.iter().any(|pc| pc.field == Some(pf)));
    }
}

#[test]
fn class_member_dmi_default_arg_var_template_and_unevaluated() {
    let src = "\
template <class T> struct Box {
  int run(T a) { return [](auto v) { return int(v) + int(sizeof(T)); }(a); }
};
template <class T> struct Dmi {
  int x = [](auto v) { return int(v) + int(sizeof(T)); }(1);
};
template <class T> int darg(int x = [](auto v) { return int(v) + int(sizeof(T)); }(1)) { return x; }
template <class T> auto vlam = [](auto v) { return int(v) + int(sizeof(T)); };
template <class T> using Uneval = decltype([](T x) { return x; });
int u() {
  Box<long> b;
  Dmi<long> d;
  Uneval<int> e{};
  return b.run(3) + d.x + darg<long>() + darg<long>() + darg<short>() + vlam<long>(2) + e(1);
}
";
    let (sm, ast) = parse(src);
    let closures = all_closures(&ast);

    // Pattern lines: 2 (Box::run), 5 (Dmi::x), 7 (darg), 8 (vlam), 9 (Uneval).
    let expected = [(2u32, 25u32, 1usize), (5, 11, 1), (7, 37, 2), (8, 32, 1), (9, 44, 1)];
    for (line, col, min_insts) in expected {
        let pats: Vec<_> = closures
            .iter()
            .copied()
            .filter(|&(_, c)| lc(&sm, &ast, c) == (line, col) && is_written_pattern(&ast, c))
            .collect();
        assert_eq!(pats.len(), 1, "expected 1 pattern at {line}:{col}");
        let (pl, pc) = pats[0];
        let insts: Vec<_> = closures
            .iter()
            .copied()
            .filter(|&(_, c)| lc(&sm, &ast, c) == (line, col) && !is_written_pattern(&ast, c))
            .collect();
        assert!(
            insts.len() >= min_insts,
            "expected >= {min_insts} insts at {line}:{col}, got {}",
            insts.len()
        );
        let p_op = ast.exprs.lambdas.get(pl).call_op.unwrap();
        let p_tmpl = ast.described_template(p_op);
        for (il, ic) in insts {
            assert_no_member_spec_on_closure(&ast, ic);
            assert_eq!(ast.instantiated_from(ic), Some(pc));
            let i_op = ast.exprs.lambdas.get(il).call_op.unwrap();
            assert_eq!(ast.instantiated_from(i_op), Some(p_op));
            if let Some(pt) = p_tmpl {
                let it = ast.described_template(i_op).unwrap();
                assert_eq!(ast.instantiated_from(it), Some(pt));
                for &sp in ast.templates.specs_of(ast.first(it)) {
                    let hops = walk_spec_template(&ast, sp);
                    assert_eq!(hops, vec![it, pt]);
                    assert_eq!(lc(&sm, &ast, *hops.last().unwrap()), (line, col));
                }
            }
        }
    }
}

#[test]
fn nested_generic_in_generic_one_hop_per_level() {
    let src = "\
template <class T> int nest(T a) {
  auto outer = [](auto u) {
    auto inner = [u](auto w) { return int(sizeof(T)) + int(u) + int(w); };
    return inner(1);
  };
  return outer(a);
}
int u() { return nest<long>(2); }
";
    let (sm, ast) = parse(src);
    let closures = all_closures(&ast);
    // 1: written outer (2:16), 2: written inner (3:18),
    // 3: outer in nest<long>, 4: inner in outer's rebuilt generic body,
    // 5: inner in outer::operator()<long> specialization.
    assert_eq!(closures.len(), 5);
    let (p_out_l, p_out_c) = closures[0];
    let (p_in_l, p_in_c) = closures[1];
    let (m_out_l, m_out_c) = closures[2];
    let (m_in_l, m_in_c) = closures[3];
    let (f_in_l, f_in_c) = closures[4];

    assert_eq!(lc(&sm, &ast, p_out_c), (2, 16));
    assert_eq!(lc(&sm, &ast, p_in_c), (3, 18));
    assert!(is_written_pattern(&ast, p_out_c));
    assert!(is_written_pattern(&ast, p_in_c));

    // Outer closure: 1 hop to written outer.
    assert_eq!(walk_instantiated_from(&ast, m_out_c), vec![p_out_c]);
    let p_out_t = ast.described_template(ast.exprs.lambdas.get(p_out_l).call_op.unwrap()).unwrap();
    let m_out_t = ast.described_template(ast.exprs.lambdas.get(m_out_l).call_op.unwrap()).unwrap();
    assert_eq!(walk_instantiated_from(&ast, m_out_t), vec![p_out_t]);

    // Inner closure: 2 distinct hops (final -> middle -> written).
    assert_eq!(walk_instantiated_from(&ast, f_in_c), vec![m_in_c, p_in_c]);
    assert_ne!(f_in_c, m_in_c);
    assert_ne!(m_in_c, p_in_c);

    let p_in_op = ast.exprs.lambdas.get(p_in_l).call_op.unwrap();
    let m_in_op = ast.exprs.lambdas.get(m_in_l).call_op.unwrap();
    let f_in_op = ast.exprs.lambdas.get(f_in_l).call_op.unwrap();
    let p_in_t = ast.described_template(p_in_op).unwrap();
    let m_in_t = ast.described_template(m_in_op).unwrap();
    let f_in_t = ast.described_template(f_in_op).unwrap();

    // Innermost specialization -> f_in_t -> m_in_t -> p_in_t (one hop per level!).
    let specs = ast.templates.specs_of(ast.first(f_in_t));
    assert_eq!(specs.len(), 1);
    let spec = specs[0];
    let tmpl_hops = walk_spec_template(&ast, spec);
    assert_eq!(tmpl_hops, vec![f_in_t, m_in_t, p_in_t]);
    for &h in &tmpl_hops {
        assert_eq!(lc(&sm, &ast, h), (3, 18));
    }
    assert!(is_written_pattern(&ast, *tmpl_hops.last().unwrap()));

    let fn_hops = walk_instantiated_from(&ast, spec);
    assert_eq!(fn_hops, vec![f_in_op, m_in_op, p_in_op]);
    assert!(is_written_pattern(&ast, *fn_hops.last().unwrap()));

    // Capture field `[u]` also hops across both levels to the written inner capture field.
    let p_uf = ast.exprs.lambdas.get(p_in_l).captures[0].field.unwrap();
    let m_uf = ast.exprs.lambdas.get(m_in_l).captures[0].field.unwrap();
    let f_uf = ast.exprs.lambdas.get(f_in_l).captures[0].field.unwrap();
    assert_eq!(walk_instantiated_from(&ast, f_uf), vec![m_uf, p_uf]);
    assert_eq!(lc(&sm, &ast, p_uf), (3, 19));
}

#[test]
fn two_instantiations_and_controls() {
    let src = "\
template <class T> int two(T a) {
  return [](auto v) { return int(sizeof(T)) + int(v); }(a);
}
int plain(int a) { return [](auto v) { return int(v); }(a); }
template <class T> int esp(T a) { return [](auto v) { return int(v); }(a); }
template <> int esp<int>(int a) { return [](auto v) { return int(v) + 1; }(a); }
template <class T> struct Wrap { int m(T a) { return [](auto v) { return int(v); }(a); } };
template <> struct Wrap<int> { int m(int a) { return [](auto v) { return int(v) + 2; }(a); } };
template <class T> int both(T a) {
  struct L { T x; int m() { return int(x); } };
  L l{a};
  auto lam = [a](int y) { return int(a) + y; };
  return l.m() + lam(1);
}
int u() {
  Wrap<int> wi;
  return two<int>(1) + two<long>(2) + plain(3) + esp<int>(4) + wi.m(5) + both<int>(6);
}
";
    let (sm, ast) = parse(src);
    let closures = all_closures(&ast);

    // two<int> and two<long>: 1 pattern at 2:10, 2 insts both pointing to it.
    let two_pat = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (2, 10) && is_written_pattern(&ast, c))
        .unwrap()
        .1;
    let two_insts: Vec<_> = closures
        .iter()
        .copied()
        .filter(|&(_, c)| lc(&sm, &ast, c) == (2, 10) && !is_written_pattern(&ast, c))
        .collect();
    assert_eq!(two_insts.len(), 2);
    for (_, ic) in two_insts {
        assert_eq!(ast.instantiated_from(ic), Some(two_pat));
    }

    // Controls: non-template fn (4:27), explicit fn spec (6:42), explicit class spec member (8:54)
    // all have empty instantiated_from walk.
    for (line, col) in [(4, 27), (6, 42), (8, 54)] {
        let cs: Vec<_> =
            closures.iter().copied().filter(|&(_, c)| lc(&sm, &ast, c) == (line, col)).collect();
        assert_eq!(cs.len(), 1, "expected 1 closure at control {line}:{col}");
        let (l, c) = cs[0];
        assert!(ast.instantiated_from(c).is_none(), "control {line}:{col} closure must be None");
        let op = ast.exprs.lambdas.get(l).call_op.unwrap();
        assert!(ast.instantiated_from(op).is_none());
        if let Some(t) = ast.described_template(op) {
            assert!(ast.instantiated_from(t).is_none());
            for &sp in ast.templates.specs_of(ast.first(t)) {
                assert_eq!(walk_spec_template(&ast, sp), vec![t]);
            }
        }
    }

    // Local class control next to lambda in `both<int>`: L, L::x, L::m unchanged.
    let local_classes: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::CXXRecord
                && ast.closure_lambda(d).is_none()
                && ast.definition(d) == Some(d)
                && sm.line_col(ast.decls.get(d).loc()).is_some_and(|p| (p.line, p.col) == (10, 10))
        })
        .collect();
    assert_eq!(local_classes.len(), 2);
    let (pat_l, inst_l) = (local_classes[0], local_classes[1]);
    assert!(ast.instantiated_from(pat_l).is_none());
    assert_eq!(ast.instantiated_from(inst_l), Some(pat_l));
    let inst_m =
        ast.members(inst_l).find(|&m| ast.decls.get(m).kind() == DeclKind::CXXMethod).unwrap();
    let (_, mspec) = ast.member_spec_info(inst_m).expect("local class method keeps MemberSpecInfo");
    assert_eq!(mspec.kind, SpecKind::ImplicitInstantiation);
}

#[test]
fn wrong_sibling_same_line_and_pack_expansion() {
    let src = "\
template <class T> int same_line(T a) {
  return [](auto x) { return int(x); }(a) + [](auto y) { return int(y) + 1; }(a);
}
template <class... Ts> int expanded(Ts... ts) {
  return (0 + ... + [](auto v) { return int(sizeof(Ts)) + int(v); }(ts));
}
int u() { return same_line<int>(1) + expanded(1, 2L, 'a'); }
";
    let (sm, ast) = parse(src);
    let closures = all_closures(&ast);

    // Two lambdas on line 2 at distinct columns (10 and 45): each links ONLY to its own column.
    let p_left = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (2, 10) && is_written_pattern(&ast, c))
        .unwrap();
    let p_right = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (2, 45) && is_written_pattern(&ast, c))
        .unwrap();
    let i_left = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (2, 10) && !is_written_pattern(&ast, c))
        .unwrap();
    let i_right = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (2, 45) && !is_written_pattern(&ast, c))
        .unwrap();

    assert_eq!(ast.instantiated_from(i_left.1), Some(p_left.1));
    assert_ne!(ast.instantiated_from(i_left.1), Some(p_right.1));
    assert_eq!(ast.instantiated_from(i_right.1), Some(p_right.1));
    assert_ne!(ast.instantiated_from(i_right.1), Some(p_left.1));

    let inst_left_tmpl =
        ast.described_template(ast.exprs.lambdas.get(i_left.0).call_op.unwrap()).unwrap();
    let pat_left_tmpl =
        ast.described_template(ast.exprs.lambdas.get(p_left.0).call_op.unwrap()).unwrap();
    let inst_right_tmpl =
        ast.described_template(ast.exprs.lambdas.get(i_right.0).call_op.unwrap()).unwrap();
    let pat_right_tmpl =
        ast.described_template(ast.exprs.lambdas.get(p_right.0).call_op.unwrap()).unwrap();
    assert_eq!(lc(&sm, &ast, ast.instantiated_from(inst_left_tmpl).unwrap()), (2, 10));
    assert_eq!(lc(&sm, &ast, ast.instantiated_from(inst_right_tmpl).unwrap()), (2, 45));
    assert_eq!(ast.instantiated_from(inst_left_tmpl), Some(pat_left_tmpl));
    assert_eq!(ast.instantiated_from(inst_right_tmpl), Some(pat_right_tmpl));

    // Pack expansion on line 5: 1 written pattern, 3 distinct instantiated closures all linking to it.
    let p_exp = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (5, 21) && is_written_pattern(&ast, c))
        .unwrap();
    let i_exps: Vec<_> = closures
        .iter()
        .copied()
        .filter(|&(_, c)| lc(&sm, &ast, c) == (5, 21) && !is_written_pattern(&ast, c))
        .collect();
    assert_eq!(i_exps.len(), 3);
    let mut ids = std::collections::HashSet::new();
    let p_exp_t = ast.described_template(ast.exprs.lambdas.get(p_exp.0).call_op.unwrap()).unwrap();
    for (il, ic) in i_exps {
        assert!(ids.insert(ic), "each pack-expansion element must have a distinct closure");
        assert_eq!(ast.instantiated_from(ic), Some(p_exp.1));
        let it = ast.described_template(ast.exprs.lambdas.get(il).call_op.unwrap()).unwrap();
        assert_eq!(ast.instantiated_from(it), Some(p_exp_t));
        let specs = ast.templates.specs_of(ast.first(it));
        assert_eq!(specs.len(), 1);
        assert_eq!(walk_spec_template(&ast, specs[0]), vec![it, p_exp_t]);
        assert_eq!(lc(&sm, &ast, p_exp_t), (5, 21));
    }
}

/// A bodyless closure conversion/invoker thunk must never enter
/// `note_used_for_instantiation` / `instantiate_function_definition` /
/// `instantiate_for_oven` or the pending instantiation queue.
///
/// Here `S<int>` forms `&decltype(l)::operator F` inside a `constexpr`
/// function where `consteval.rs` scans `DeclRefExpr`s of `constexpr`
/// functions without calling `define_lambda_conversion`: without the
/// `closure_thunk` guard, `note_used_for_instantiation` sees
/// `definition(conv).is_none() && instantiated_from(conv).is_some()` and
/// queues `conv` into the pending instantiation queue (or emits an
/// instantiation report entry for the bodyless thunk).
#[test]
fn closure_thunk_not_queued_for_instantiation() {
    let src = "\
template <auto P> struct Tag { static constexpr bool ok = (P != nullptr); };
template <class T> struct S {
  using F = int(*)(int);
  static constexpr auto l = [](int x) { return x + 1; };
  static constexpr F force_pat = l;
  static constexpr bool check() {
    return Tag<&decltype(l)::operator F>::ok;
  }
};
static_assert(S<int>::check());
";
    let (_sm, ast) = parse_with(src, Std::Cxx20, |opts| {
        opts.inst_report = kiln_sema::templ::report::ReportFormat::All;
    });
    let closures = all_closures(&ast);
    assert_eq!(closures.len(), 2);
    let (p_conv, _) = closure_conv(&ast, closures[0].1).unwrap();
    let (i_conv, _) = closure_conv(&ast, closures[1].1).unwrap();
    assert_eq!(ast.instantiated_from(i_conv), Some(p_conv));
    assert!(ast.closure_thunk(i_conv).is_some());
    assert!(
        !ast.templates.end_of_tu_defs().contains(&i_conv),
        "closure conversion thunk must never be queued for end-of-TU instantiation"
    );
    assert!(
        !ast.decls.fn_def_insts().iter().any(|&(d, _)| d == i_conv),
        "closure conversion thunk must never be instantiated as a function definition"
    );
}

/// With written-refs + verification enabled (`verify_written_refs`),
/// (a) a lambda built inside a non-recording frame (SFINAE / requires / noexcept
/// probe) must not fail verification because its call operator now has
/// `instantiated_from`, and (b) a lambda in a class template DMI must not be
/// misclassified as an unnamed member class by `inst_spec_owner`.
#[test]
fn written_refs_verifier_nonrecording_and_dmi_closure() {
    let src = "\
struct IntBox { using type = int; };
template <class T> struct Dmi {
  int x = [](int v) -> typename T::type { return v; }(1);
};
template <class T> using AliasLam = decltype([](int v) -> typename T::type { return v; });
int u() {
  Dmi<IntBox> d;
  AliasLam<IntBox> lam{};
  return d.x + lam(1);
}
";
    let (sm, ast) = parse_with(src, Std::Cxx20, |opts| {
        opts.written_refs = true;
        opts.written_ref_keys = true;
        opts.decl_extents = true;
        opts.verify_written_refs = true;
    });
    // Also verify the DMI closure link is intact under full written-refs verification.
    let closures = all_closures(&ast);
    let p_dmi = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (3, 11) && is_written_pattern(&ast, c))
        .unwrap()
        .1;
    let i_dmi = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (3, 11) && !is_written_pattern(&ast, c))
        .unwrap()
        .1;
    assert_eq!(ast.instantiated_from(i_dmi), Some(p_dmi));
    assert!(ast.decls.get(i_dmi).has(DeclFlags::IMPLICIT));
}

/// Pins `Ast::function_pattern`, `pretty_function` (`__PRETTY_FUNCTION__`), and
/// `Ast::spec_origin` on instantiated non-generic and generic closures:
/// - `pretty_function` prints `(T) const` for a non-generic closure in a
///   template (matching clang 19 / 22) and `(int, auto) const [y:auto = double]`
///   for a generic closure's call operator specialization (stopping at the
///   instantiated closure's template pattern, matching clang 19 / 22).
/// - `Ast::spec_origin` on a `SpecRef` targeting an instantiated closure's call
///   operator walks through `instantiated_from` to the written pattern's call
///   operator (or its `FunctionTemplate` when generic).
#[test]
fn pretty_function_and_spec_origin_for_instantiated_closures() {
    use kiln_ast::dump::{AstNames, pretty_function};
    let src = "\
template <class T> const char *f_ng() {
  auto lam = [](T x) { return __PRETTY_FUNCTION__; };
  return lam(T{});
}
template <class T> const char *f_gen() {
  auto lam = [](T x, auto y) { return __PRETTY_FUNCTION__; };
  return lam(T{}, 1.0);
}
const char *use_both() {
  return f_ng<int>() ? f_gen<int>() : nullptr;
}
";
    let (sm, ast) = parse_with(src, Std::Cxx20, |opts| {
        opts.written_refs = true;
        opts.written_ref_keys = true;
    });
    let closures = all_closures(&ast);
    let p_ng = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (2, 14) && is_written_pattern(&ast, c))
        .unwrap();
    let i_ng = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (2, 14) && !is_written_pattern(&ast, c))
        .unwrap();
    let p_gen = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (6, 14) && is_written_pattern(&ast, c))
        .unwrap();
    let i_gen = closures
        .iter()
        .copied()
        .find(|&(_, c)| lc(&sm, &ast, c) == (6, 14) && !is_written_pattern(&ast, c))
        .unwrap();

    let p_ng_op = ast.exprs.lambdas.get(p_ng.0).call_op.unwrap();
    let i_ng_op = ast.exprs.lambdas.get(i_ng.0).call_op.unwrap();
    let p_gen_op = ast.exprs.lambdas.get(p_gen.0).call_op.unwrap();
    let p_gen_tmpl = ast.described_template(p_gen_op).unwrap();
    let i_gen_op = ast.exprs.lambdas.get(i_gen.0).call_op.unwrap();
    let i_gen_tmpl = ast.described_template(i_gen_op).unwrap();
    let i_gen_spec = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::CXXMethod
                && ast.spec_info(d).is_some_and(|(_, s)| s.template == i_gen_tmpl)
        })
        .expect("generic closure operator()<double> specialization");

    // `Ast::function_pattern` walks all the way to the written pattern.
    assert_eq!(ast.function_pattern(i_ng_op), p_ng_op);
    assert_eq!(ast.function_pattern(i_gen_spec), p_gen_op);

    // `pretty_function` matches clang 19 / 22 on both non-generic and generic.
    let names = AstNames::new(&ast);
    let ng_pf = pretty_function(&names, i_ng_op, true);
    assert!(ng_pf.ends_with("operator()(T) const"), "got: {ng_pf}");
    let gen_pf = pretty_function(&names, i_gen_spec, true);
    assert!(gen_pf.ends_with("operator()(int, auto) const [y:auto = double]"), "got: {gen_pf}");

    // `Ast::spec_origin` reaches the written pattern call operator / template.
    let ng_rows: Vec<_> = ast
        .written_refs
        .specs()
        .filter_map(|(_, r)| (r.entity == Some(i_ng_op)).then_some(r))
        .collect();
    assert!(!ng_rows.is_empty(), "expected SpecRef targeting non-generic instantiated call_op");
    for row in ng_rows {
        assert_eq!(ast.spec_origin(row), Some(ast.first(p_ng_op)));
    }
    let gen_rows: Vec<_> = ast
        .written_refs
        .specs()
        .filter_map(|(_, r)| (r.entity == Some(i_gen_spec)).then_some(r))
        .collect();
    assert!(!gen_rows.is_empty(), "expected SpecRef targeting generic instantiated call_op spec");
    for row in gen_rows {
        assert_eq!(ast.spec_origin(row), Some(ast.first(p_gen_tmpl)));
    }
}
