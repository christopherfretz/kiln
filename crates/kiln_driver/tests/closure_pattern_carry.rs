//! Pattern-origin links (`Ast::instantiated_from`, spec/ast.md §8.2,
//! WP-5495) for closure types and their members across precompiled headers
//! (PCH snapshots) and C++20 native module declaration images
//! (`-fkiln-bmi-image`), pinned to `aarch64-unknown-linux-gnu`.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

use kiln_ast::decl::DeclKind;
use kiln_ast::ids::LambdaId;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_source::SourceManager;

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn kiln(dir: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), stderr)
}

fn lc(sm: &SourceManager, ast: &Ast, d: DeclId) -> (u32, u32) {
    let p = sm.line_col(ast.decls.get(d).loc()).expect("valid loc");
    (p.line, p.col)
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

/// PCH snapshot carry: direct vs restored compile produce identical IR when
/// templates with lambdas are instantiated both before the snapshot and after
/// restore. (Exact AST `instantiated_from` assertions on the restored AST live
/// in `pch_snapshot::tests::closure_pattern_links_survive_real_pch_restore`.)
#[test]
fn pch_snapshot_before_and_after_ir_matches() {
    let dir = scratch("closure-pch");
    let header = "\
#pragma once
template <class... T> int each(int a) {
  return [](auto v) { return int(sizeof...(T)) + int(v); }(a);
}
template <class T> auto vlam = [](auto v) { return int(v) + int(sizeof(T)); };
inline int pre = each<int, long>(1) + vlam<int>(2);
";
    let main = "int post() { return pre + each<short>(3) + vlam<long>(4); }\n";
    std::fs::write(dir.join("p.h"), header).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();

    let ir = [TARGET, "-std=c++20", "-S", "-emit-llvm", "-O0"];
    let (code, err) =
        kiln(&dir, &[&ir[..], &["-include", "p.h", "m.cpp", "-o", "direct.ll"]].concat());
    assert_eq!(code, 0, "{err}");
    let (code, err) = kiln(&dir, &[TARGET, "-std=c++20", "-x", "c++-header", "p.h", "-o", "p.pch"]);
    assert_eq!(code, 0, "{err}");
    let (code, err) =
        kiln(&dir, &[&ir[..], &["-include-pch", "p.pch", "m.cpp", "-o", "restored.ll"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot-timing: restore"), "snapshot was not restored:\n{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("restored.ll")).unwrap(),
        std::fs::read_to_string(dir.join("direct.ll")).unwrap()
    );
}

/// Pattern-in-BMI, instantiated-in-consumer: a native module declaration image
/// carries the template patterns' closures, call operators, conversion
/// functions, static invokers, and capture fields; instantiating them in the
/// importing consumer links every instantiated closure and member back to the
/// imported written pattern at its exact source location.
#[test]
#[allow(clippy::too_many_lines, reason = "end-to-end BMI build, import, and AST link checks")]
fn pattern_in_bmi_instantiated_in_consumer() {
    let dir = scratch("closure-bmi-pat");
    let unit = "\
export module pat;
export template <class... T> int each(int a) {
  return [](auto v) { return int(sizeof...(T)) + int(v); }(a);
}
export template <class T> int ng(T a, int b) {
  auto l1 = [](T x) { return int(x); };
  int (*fp)(T) = l1;
  auto l2 = [a, &b, z = a + 1](int y) { return int(a) + b + int(z) + y; };
  return fp(a) + l2(1);
}
export template <class T> struct Dmi {
  int x = [](auto v) { return int(v) + int(sizeof(T)); }(1);
};
export template <class T> int darg(int x = [](auto v) { return int(v) + int(sizeof(T)); }(1)) {
  return x;
}
";
    let main = "\
import pat;
int u() {
  Dmi<long> d;
  return each<int, long>(1) + ng<int>(1, 2) + d.x + darg<short>();
}
";
    std::fs::write(dir.join("pat.cppm"), unit).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();
    let pcm = dir.join("pat.pcm");
    let pcm_s = pcm.to_str().unwrap();

    let (code, err) = kiln(
        &dir,
        &[
            "-v",
            TARGET,
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "pat.cppm",
            "-o",
            pcm_s,
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "expected declaration image:\n{err}");

    let mod_flag = format!("-fmodule-file=pat={pcm_s}");
    let (code, err) = kiln(
        &dir,
        &["-v", TARGET, "-std=c++20", "-fsyntax-only", "-fkiln-bmi-image", &mod_flag, "m.cpp"],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("imported 'pat' from its declaration image"), "{err}");

    let cl: Vec<String> = [
        TARGET,
        "-fsyntax-only",
        "-std=c++20",
        "-fkiln-bmi-image",
        &mod_flag,
        dir.join("m.cpp").to_str().unwrap(),
    ]
    .iter()
    .map(|&s| s.to_owned())
    .collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let closures: Vec<(LambdaId, DeclId)> = (1..=ast.exprs.lambdas.len())
            .map(|i| {
                let l = LambdaId::new(u32::try_from(i).unwrap());
                (l, ast.exprs.lambdas.get(l).closure)
            })
            .collect();
        // 5 imported patterns + 5 consumer instantiations = 10 closures.
        assert_eq!(closures.len(), 10);

        for (line, col, generic) in
            [(3u32, 10u32, true), (6, 13, false), (8, 13, false), (12, 11, true), (14, 44, true)]
        {
            let pat = closures
                .iter()
                .copied()
                .find(|&(_, c)| lc(sm, ast, c) == (line, col) && ast.instantiated_from(c).is_none())
                .unwrap_or_else(|| panic!("missing imported pattern at {line}:{col}"));
            let inst = closures
                .iter()
                .copied()
                .find(|&(_, c)| lc(sm, ast, c) == (line, col) && ast.instantiated_from(c).is_some())
                .unwrap_or_else(|| panic!("missing consumer inst at {line}:{col}"));

            assert_eq!(ast.instantiated_from(inst.1), Some(pat.1));
            let p_op = ast.exprs.lambdas.get(pat.0).call_op.unwrap();
            let i_op = ast.exprs.lambdas.get(inst.0).call_op.unwrap();
            assert_eq!(ast.instantiated_from(i_op), Some(p_op));
            if generic {
                let p_t = ast.described_template(p_op).unwrap();
                let i_t = ast.described_template(i_op).unwrap();
                assert_eq!(ast.instantiated_from(i_t), Some(p_t));
                let specs = ast.templates.specs_of(ast.first(i_t));
                assert_eq!(specs.len(), 1);
                let (_, si) = ast.spec_info(specs[0]).unwrap();
                assert_eq!(si.template, i_t);
                assert_eq!(ast.instantiated_from(si.template), Some(p_t));
                assert_eq!(lc(sm, ast, p_t), (line, col));
            }
            if let (Some((pc, _)), Some((ic, _))) =
                (closure_conv(ast, pat.1), closure_conv(ast, inst.1))
            {
                assert_eq!(ast.instantiated_from(ic), Some(pc));
            }
            if let (Some(pi), Some(ii)) = (ast.closure_invoker(pat.1), ast.closure_invoker(inst.1))
            {
                assert_eq!(ast.instantiated_from(ii), Some(pi));
            }
            let pcaps = &ast.exprs.lambdas.get(pat.0).captures;
            let icaps = &ast.exprs.lambdas.get(inst.0).captures;
            assert_eq!(pcaps.len(), icaps.len());
            for (pc, ic) in pcaps.iter().zip(icaps) {
                assert_eq!(ast.instantiated_from(ic.field.unwrap()), pc.field);
            }
        }
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

/// Producer-instantiated local-class & closure control across a native module
/// declaration image: instantiations produced in the module interface (`mk_local<int>`,
/// `mk_lam<int>`) are carried through their enclosing specialization records and
/// re-instantiated from the carried patterns on import, so BOTH local classes
/// (`L`, `L::x`) and closures (`CXXRecord`, `operator()`, capture fields) retain
/// their `Ast::instantiated_from` links uniformly with zero image format changes.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "end-to-end BMI build, import, and local-class vs closure uniformity check"
)]
fn producer_instantiated_local_class_and_closure_bmi_control() {
    let dir = scratch("closure-bmi-prod");
    let unit = "\
export module prod;
export template <class T> int mk_local(T a) {
  struct L { T x; };
  L l{a};
  return int(l.x);
}
export inline int use_local() { return mk_local<int>(1); }
export template <class T> int mk_lam(T a) {
  auto l = [a](int y) { return int(a) + y; };
  return l(1);
}
export inline int use_lam() { return mk_lam<int>(2); }
";
    let main = "\
import prod;
int u() { return use_local() + use_lam(); }
";
    std::fs::write(dir.join("prod.cppm"), unit).unwrap();
    std::fs::write(dir.join("m.cpp"), main).unwrap();
    let pcm = dir.join("prod.pcm");
    let pcm_s = pcm.to_str().unwrap();

    let (code, err) = kiln(
        &dir,
        &[
            "-v",
            TARGET,
            "-std=c++20",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "prod.cppm",
            "-o",
            pcm_s,
        ],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "expected declaration image:\n{err}");
    let mod_flag = format!("-fmodule-file=prod={pcm_s}");
    let (code, err) = kiln(
        &dir,
        &["-v", TARGET, "-std=c++20", "-fsyntax-only", "-fkiln-bmi-image", &mod_flag, "m.cpp"],
    );
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("imported 'prod' from its declaration image"), "{err}");

    let cl: Vec<String> = [
        TARGET,
        "-fsyntax-only",
        "-std=c++20",
        "-fkiln-bmi-image",
        &mod_flag,
        dir.join("m.cpp").to_str().unwrap(),
    ]
    .iter()
    .map(|&s| s.to_owned())
    .collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let local_classes: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::CXXRecord
                    && ast.closure_lambda(d).is_none()
                    && ast.definition(d) == Some(d)
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|s| ast.symbols().as_str(s) == "L")
            })
            .collect();
        assert_eq!(local_classes.len(), 2);
        let (pat_l, inst_l) = (local_classes[0], local_classes[1]);
        assert!(ast.instantiated_from(pat_l).is_none());
        assert_eq!(ast.instantiated_from(inst_l), Some(pat_l));
        let pat_x = ast
            .members(ast.first(pat_l))
            .find(|&m| ast.decls.get(m).kind() == DeclKind::Field)
            .unwrap();
        let inst_x = ast
            .members(ast.first(inst_l))
            .find(|&m| ast.decls.get(m).kind() == DeclKind::Field)
            .unwrap();
        assert_eq!(ast.instantiated_from(inst_x), Some(pat_x));

        let closures: Vec<(LambdaId, DeclId)> = (1..=ast.exprs.lambdas.len())
            .map(|i| {
                let l = LambdaId::new(u32::try_from(i).unwrap());
                (l, ast.exprs.lambdas.get(l).closure)
            })
            .collect();
        // 1 imported pattern (`mk_lam` at 9:12) + 1 producer-triggered instantiation.
        assert_eq!(closures.len(), 2);
        let pat = closures
            .iter()
            .copied()
            .find(|&(_, c)| lc(sm, ast, c) == (9, 12) && ast.instantiated_from(c).is_none())
            .unwrap();
        let inst = closures
            .iter()
            .copied()
            .find(|&(_, c)| lc(sm, ast, c) == (9, 12) && ast.instantiated_from(c).is_some())
            .unwrap();
        assert_eq!(ast.instantiated_from(inst.1), Some(pat.1));
        assert_eq!(
            ast.instantiated_from(ast.exprs.lambdas.get(inst.0).call_op.unwrap()),
            ast.exprs.lambdas.get(pat.0).call_op
        );
        assert_eq!(
            ast.instantiated_from(ast.exprs.lambdas.get(inst.0).captures[0].field.unwrap()),
            ast.exprs.lambdas.get(pat.0).captures[0].field
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

/// Pins the `decl_identity_key` closure-member guard (`bmi_ast/inst/identity.rs`)
/// and `kiln_abi::emission::Emit` answers on instantiated closures:
/// - An instantiated closure's call operator (including under an alias template
///   in another namespace whose pattern closure is unnumbered, and a generic
///   closure's `operator()` template + specialization) encodes under its own
///   instantiated closure (`ENT_IDENTITY` / `ENT_SPEC`) rather than walking
///   `instantiated_from` (`ENT_PATTERN`) into the unnumbered pattern closure,
///   both with and without namespace rename normalization.
/// - `Emit::is_implicit_instantiation` and `Emit::class_is_templated_or_instantiated`
///   answer `true` for the instantiated closure record (uniform with instantiated
///   local classes) while `is_implicit_instantiation` stays `false` for a
///   non-generic closure's call operator.
#[test]
fn decl_identity_key_and_emission_for_instantiated_closure_members() {
    use kiln_abi::emission::{EmissionOpts, Emit};
    use kiln_driver::{NamespaceRename, decl_identity_key};

    let dir = scratch("wp5495_identity_emission");
    let src = "\
namespace n {
template <class T> using AliasNg = decltype([](T x) { return x; });
template <class T> using AliasGen = decltype([](T x, auto y) { return x + y; });
}
inline int u() {
  return n::AliasNg<int>{}(1) + n::AliasGen<int>{}(2, 3);
}
int use() { return u(); }
";
    let path = dir.join("u.cpp");
    std::fs::write(&path, src).unwrap();
    let cl: Vec<String> = [TARGET, "-fsyntax-only", "-std=c++20", path.to_str().unwrap()]
        .iter()
        .map(|&s| s.to_owned())
        .collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let rename = Some(NamespaceRename { from: &["n"], to: &["moved_n"] });
        let closures: Vec<(LambdaId, DeclId)> = (1..=ast.exprs.lambdas.len())
            .map(|i| {
                let l = LambdaId::new(u32::try_from(i).unwrap());
                (l, ast.exprs.lambdas.get(l).closure)
            })
            .collect();
        let inst_ng = closures
            .iter()
            .copied()
            .find(|&(_, c)| lc(sm, ast, c) == (2, 45) && ast.instantiated_from(c).is_some())
            .expect("instantiated non-generic alias closure");
        let inst_gen = closures
            .iter()
            .copied()
            .find(|&(_, c)| lc(sm, ast, c) == (3, 46) && ast.instantiated_from(c).is_some())
            .expect("instantiated generic alias closure");

        let ng_op = ast.exprs.lambdas.get(inst_ng.0).call_op.unwrap();
        let ng_key = decl_identity_key(ast, sm, ng_op, None)
            .expect("instantiated alias closure operator() must remain keyable");
        assert_eq!(
            ng_key[0], b'I',
            "closure operator() must encode via ENT_IDENTITY, not ENT_PATTERN"
        );
        let ng_key_renamed = decl_identity_key(ast, sm, ng_op, rename)
            .expect("instantiated alias closure operator() must remain keyable under rename");
        assert_eq!(ng_key_renamed[0], b'I');

        let gen_op = ast.exprs.lambdas.get(inst_gen.0).call_op.unwrap();
        let gen_tmpl = ast.described_template(gen_op).unwrap();
        let gen_spec = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::CXXMethod
                    && ast.spec_info(d).is_some_and(|(_, s)| s.template == gen_tmpl)
            })
            .expect("generic alias closure operator()<int> specialization");
        let gen_tmpl_key = decl_identity_key(ast, sm, gen_tmpl, None)
            .expect("instantiated generic closure operator() template must remain keyable");
        assert_eq!(gen_tmpl_key[0], b'I');
        let gen_tmpl_key_renamed = decl_identity_key(ast, sm, gen_tmpl, rename)
            .expect("generic alias closure template must remain keyable under rename");
        assert_eq!(gen_tmpl_key_renamed[0], b'I');
        let gen_spec_key = decl_identity_key(ast, sm, gen_spec, None)
            .expect("instantiated generic closure operator()<int> must remain keyable");
        assert_eq!(gen_spec_key[0], b'S');
        let gen_spec_key_renamed = decl_identity_key(ast, sm, gen_spec, rename)
            .expect("generic alias closure specialization must remain keyable under rename");
        assert_eq!(gen_spec_key_renamed[0], b'S');

        let emit = Emit::new(ast, EmissionOpts::default());
        assert!(emit.is_implicit_instantiation(inst_ng.1));
        assert!(emit.class_is_templated_or_instantiated(inst_ng.1));
        assert!(!emit.is_implicit_instantiation(ng_op));
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

/// Pins that the `step_ent` closure-member guard in `bmi_ast/inst/identity.rs`
/// is narrowed to members of the closure record and init-capture variables
/// only, leaving body locals (`static int s`, plain `int l`, local `struct L`
/// and `L::m`, structured-binding decomposition variable, and nested lambdas)
/// and `symbols_depending_on` for the enclosing namespace unchanged against
/// main.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins body locals, nested lambda, and static local linkage"
)]
fn body_locals_and_nested_lambda_in_closure_keep_main_identity_and_linkage() {
    use kiln_ast::names::DeclName;
    use kiln_driver::{
        DependencyMatches, UnkeyableReason, attributed_linkage_names, decl_identity_key,
        decl_identity_key_or_reason,
    };

    let dir = scratch("wp5495_body_locals_nested");
    let src = "\
namespace n {
struct Pair { int a; int b; };
template <class T>
auto f() {
  return [x = T()](T a) {
    static int s;
    int l = 0;
    struct L { int m; };
    auto [p, q] = Pair{a, a};
    auto inner = [a](int y) { return a + y; };
    return x + a + s + l + p + q + L{1}.m + inner(2);
  };
}
}
inline int call_f() { return n::f<int>()(1); }
int entry() { return call_f(); }
";
    let path = dir.join("u.cpp");
    std::fs::write(&path, src).unwrap();
    let cl: Vec<String> =
        [TARGET, "-fsyntax-only", "-std=c++20", "-fkiln-written-refs", path.to_str().unwrap()]
            .iter()
            .map(|&s| s.to_owned())
            .collect();
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.static_init_facts = true;
    let r = run_front_end("kiln++", &cl, opts, |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let closures: Vec<(LambdaId, DeclId)> = (1..=ast.exprs.lambdas.len())
            .map(|i| {
                let l = LambdaId::new(u32::try_from(i).unwrap());
                (l, ast.exprs.lambdas.get(l).closure)
            })
            .collect();
        let outer_inst = closures
            .iter()
            .copied()
            .find(|&(_, c)| lc(sm, ast, c) == (5, 10) && ast.instantiated_from(c).is_some())
            .expect("instantiated outer closure");
        let inner_inst = closures
            .iter()
            .copied()
            .find(|&(_, c)| lc(sm, ast, c) == (10, 18) && ast.instantiated_from(c).is_some())
            .expect("instantiated nested closure");
        let outer_op = ast.exprs.lambdas.get(outer_inst.0).call_op.unwrap();
        let inner_op = ast.exprs.lambdas.get(inner_inst.0).call_op.unwrap();

        // Init-capture variable `x` (matched by the narrowed guard -> Local).
        let init_cap_x = ast
            .exprs
            .lambdas
            .get(outer_inst.0)
            .captures
            .iter()
            .find_map(|cap| (cap.init).then_some(cap.var).flatten())
            .expect("init-capture x");
        assert!(ast.instantiated_from(init_cap_x).is_some());
        assert_eq!(
            decl_identity_key_or_reason(ast, sm, init_cap_x, None),
            Err(UnkeyableReason::Local)
        );

        // Body locals under `outer_op` (NOT matched by the narrowed guard).
        let find_var = |name: &str| {
            let sym = ast.symbols().get(name).unwrap();
            ast.decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::Var
                        && ast.decls.get(d).ctx() == Some(outer_op)
                        && ast.decls.get(d).name() == DeclName::ident(sym)
                })
                .unwrap_or_else(|| panic!("missing var {name}"))
        };
        let static_s = find_var("s");
        let local_l = find_var("l");
        let decomp_v = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Var
                    && ast.decls.get(d).ctx() == Some(outer_op)
                    && ast.decls.get(d).name().is_empty()
                    && ast.decls.var(d).is_some()
                    && d != init_cap_x
            })
            .expect("structured binding decomposition var");
        let local_cls = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::CXXRecord
                    && ast.decls.get(d).ctx() == Some(outer_op)
                    && ast.closure_lambda(d).is_none()
            })
            .expect("local struct L");
        let local_m = ast
            .members(ast.first(local_cls))
            .find(|&d| ast.decls.get(d).kind() == DeclKind::Field)
            .expect("L::m");

        // All body locals stay unkeyable (Local) as on main, while the outer
        // and nested closure records and call operators keep their exact
        // `L` / `ENT_IDENTITY` keys.
        let s_res = decl_identity_key_or_reason(ast, sm, static_s, None);
        let l_res = decl_identity_key_or_reason(ast, sm, local_l, None);
        let d_res = decl_identity_key_or_reason(ast, sm, decomp_v, None);
        let cls_res = decl_identity_key_or_reason(ast, sm, local_cls, None);
        let m_res = decl_identity_key_or_reason(ast, sm, local_m, None);
        let outer_cls_key = decl_identity_key(ast, sm, outer_inst.1, None)
            .expect("outer instantiated closure must have a key");
        let outer_op_key = decl_identity_key(ast, sm, outer_op, None)
            .expect("outer instantiated call operator must have a key");
        let inner_cls_key = decl_identity_key(ast, sm, inner_inst.1, None)
            .expect("nested instantiated closure must have a key");
        let inner_op_key = decl_identity_key(ast, sm, inner_op, None)
            .expect("nested instantiated call operator must have a key");
        assert_eq!(s_res, Err(UnkeyableReason::Local));
        assert_eq!(l_res, Err(UnkeyableReason::Local));
        assert_eq!(d_res, Err(UnkeyableReason::Local));
        assert_eq!(cls_res, Err(UnkeyableReason::Local));
        assert_eq!(m_res, Err(UnkeyableReason::Local));
        assert_eq!(outer_cls_key[0], b'L');
        assert_eq!(outer_op_key[0], b'I');
        assert_eq!(inner_cls_key[0], b'L');
        assert_eq!(inner_op_key[0], b'I');

        // Verify `attributed_linkage_names` + `symbols_depending_on(&[ns_key])`
        // finds the `static int s` symbol (in `n::f<int>`'s group) depending on `n`.
        let tu = attributed_linkage_names(fe, None);
        let ns_sym = ast.symbols().get("n").unwrap();
        let ns = ast.lookup_local(ast.tu, DeclName::ident(ns_sym)).single().unwrap();
        let ns_key = decl_identity_key(ast, sm, ns, None).unwrap();
        let matches = tu.symbols_depending_on(&[&ns_key]);
        let deps = match &matches {
            DependencyMatches::Complete(v) => v.as_slice(),
            DependencyMatches::Partial { dependents, .. } => dependents.as_slice(),
        };
        let dep_names: Vec<&str> = deps
            .iter()
            .filter_map(|&(ei, si)| {
                tu.entities[ei].symbols.as_ref().ok()?.get(si).map(|s| s.name.as_ref())
            })
            .collect();
        assert!(
            matches!(matches, DependencyMatches::Complete(_)),
            "expected Complete dependency match for namespace n, got {matches:?}"
        );
        assert!(
            dep_names.contains(&"_ZZZN1n1fIiEEDavENKUliE_clEiE1s"),
            "expected static local `s` symbol in namespace n dependents, got {dep_names:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}
