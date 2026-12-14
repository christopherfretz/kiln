//! End-to-end verification of `Ast::copy_origin`, `ReachableExpr`, and
//! `PatternNodeEntry` (WP-5216) across:
//! - PCH snapshots (`FORMAT_VERSION` 329);
//! - BMI module declaration images (`IMAGE_VERSION` 209).
#![forbid(unsafe_code)]

mod scratch;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::decl::{DeclFlags, DeclKind, FriendKind, FriendTarget};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::RawId;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}

fn in_dir(dir: &Path) -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.working_directory = Some(dir.to_owned());
    o
}

fn run_cli_full(dir: &Path, args: &[&str]) -> (String, String) {
    let out =
        Command::new(kilnpp()).args(args).current_dir(dir).stdin(Stdio::null()).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "kiln++ {args:?} failed:\nstdout:\n{stdout}\nstderr:\n{stderr}");
    (stdout, stderr)
}

fn run_cli(dir: &Path, args: &[&str]) -> String {
    run_cli_full(dir, args).0
}

#[derive(Debug, PartialEq, Eq)]
struct CopySummary {
    pat_friends: usize,
    inst_friends: usize,
    dep_ref_copies: usize,
    binop_copies: usize,
    total_copies: usize,
    synth_copies: usize,
}

fn is_implicit_wrapper(k: ExprKind) -> bool {
    matches!(
        k,
        ExprKind::ImplicitCastExpr
            | ExprKind::ConstantExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups
    )
}

fn param_index_in(ast: &Ast, fn_decl: DeclId, parm: DeclId) -> Option<usize> {
    let f = ast.decls.function(fn_decl)?;
    ast.lists.iter::<DeclId>(f.params).position(|p| p == parm)
}

fn same_or_instantiated_from(ast: &Ast, d_r: DeclId, d_p: DeclId) -> bool {
    let nr = ast.decls.get(d_r);
    let np = ast.decls.get(d_p);
    if nr.kind() == np.kind() && nr.name() == np.name() && nr.loc() == np.loc() {
        return true;
    }
    if nr.kind() == DeclKind::ParmVar
        && np.kind() == DeclKind::ParmVar
        && let (Some(fn_r), Some(fn_p)) = (nr.ctx(), np.ctx())
        && ast.decls.get(fn_r).kind().is_function()
        && ast.decls.get(fn_p).kind().is_function()
        && let (Some(ir), Some(ip)) =
            (param_index_in(ast, fn_r, d_r), param_index_in(ast, fn_p, d_p))
        && ir == ip
        && same_or_instantiated_from(ast, fn_r, fn_p)
    {
        return true;
    }
    let target = ast.first(d_p);
    let target_pat = ast.template_info(target).and_then(|ti| ti.pattern).map(|p| ast.first(p));
    let mut cur = d_r;
    for _ in 0..32 {
        let cf = ast.first(cur);
        if cf == target || target_pat == Some(cf) {
            return true;
        }
        if let Some(p) = ast.instantiated_from(cur) {
            cur = p;
            continue;
        }
        if cf != cur
            && let Some(p) = ast.instantiated_from(cf)
        {
            cur = p;
            continue;
        }
        if let Some((_, info)) = ast.spec_info(cf) {
            let mut tmpl_cur = info.template;
            for _ in 0..16 {
                let tmpl_f = ast.first(tmpl_cur);
                if tmpl_f == target || target_pat == Some(tmpl_f) {
                    return true;
                }
                if let Some(ti) = ast.template_info(tmpl_f)
                    && ti.pattern.is_some_and(|p| ast.first(p) == target)
                {
                    return true;
                }
                if let Some(next_t) = ast.instantiated_from(tmpl_cur).or_else(|| {
                    (tmpl_f != tmpl_cur).then(|| ast.instantiated_from(tmpl_f)).flatten()
                }) && next_t != tmpl_cur
                {
                    tmpl_cur = next_t;
                    continue;
                }
                break;
            }
            let tf = ast.first(info.from);
            if tf == target || target_pat == Some(tf) {
                return true;
            }
            if let Some(ti) = ast.template_info(tf)
                && ti.pattern.is_some_and(|p| ast.first(p) == target)
            {
                return true;
            }
            if tf != cf {
                cur = tf;
                continue;
            }
        }
        break;
    }
    false
}

fn is_friend_owned_spec(
    ast: &Ast,
    spec_decl: DeclId,
    tmpl: DeclId,
    pat_friend_fn_decls: &BTreeSet<DeclId>,
) -> bool {
    if ast.decls.function(spec_decl).is_some_and(|f| f.body.is_some()) {
        let pdef = ast.instantiated_from(spec_decl).map(|p| ast.definition(p).unwrap_or(p));
        return pdef.is_some_and(|p| pat_friend_fn_decls.contains(&p));
    }
    let Some(pat) = ast.template_info(tmpl).and_then(|ti| ti.pattern) else {
        return false;
    };
    if let Some(def) = ast.definition(pat) {
        return pat_friend_fn_decls.contains(&def);
    }
    ast.redecls_of(pat).all(|r| ast.decls.get(r).misc().friend() != FriendKind::None)
}

#[allow(clippy::too_many_lines)]
fn inspect_copy_origins(ast: &Ast, label: &str) -> CopySummary {
    let orphans = ast.unreachable_exprs();
    for &e in &orphans {
        assert!(
            !ast.is_friend_copy(e),
            "{label}: orphaned friend copy e{} -> {:?}",
            e.raw(),
            ast.copy_origin(e)
        );
    }
    let mut pat_friends = Vec::new();
    let mut pat_friend_fn_decls = BTreeSet::new();
    let mut inst_friends = Vec::new();
    let mut fn_specs = Vec::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.kind() == DeclKind::Friend {
            let Some(c) = n.ctx() else { continue };
            let is_pat = ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX)
                || (ast.spec_info(c).is_none() && ast.instantiated_from(c).is_none());
            if is_pat {
                pat_friends.push(d);
                if let FriendTarget::Decl(t) = ast.decls.friend_target(d) {
                    if ast.decls.get(t).kind().is_function() {
                        pat_friend_fn_decls.insert(t);
                    } else if let Some(p) = ast.template_info(t).and_then(|ti| ti.pattern) {
                        pat_friend_fn_decls.insert(p);
                    }
                }
            } else {
                inst_friends.push(d);
            }
            continue;
        }
        if n.kind() == DeclKind::Function
            && let Some((_, info)) = ast.spec_info(d)
        {
            fn_specs.push((d, info.template));
        }
    }
    for (spec_d, tmpl) in fn_specs {
        if is_friend_owned_spec(ast, spec_d, tmpl, &pat_friend_fn_decls) {
            inst_friends.push(spec_d);
        }
    }

    let mut pat_exprs = BTreeSet::new();
    let mut by_key: BTreeMap<(u32, u32), Vec<ExprId>> = BTreeMap::new();
    for &fd in &pat_friends {
        for r in ast.decl_reachable_exprs(fd) {
            assert!(!r.is_copy, "{label}: pattern friend d{} has copy e{}", fd.raw(), r.expr.raw());
            if pat_exprs.insert(r.expr) {
                let n = ast.exprs.get(r.expr);
                if n.loc().is_valid() {
                    by_key.entry((n.loc().to_raw(), n.kind() as u32)).or_default().push(r.expr);
                }
            }
        }
    }

    let mut dep_ref_copies = 0usize;
    let mut binop_copies = 0usize;
    let mut total_copies = 0usize;
    let mut synth_copies = 0usize;
    let mut inst_friend_exprs = BTreeSet::new();
    for &fd in &inst_friends {
        for r in ast.decl_reachable_exprs(fd) {
            inst_friend_exprs.insert(r.expr);
            assert_eq!(r.copy_origin, ast.copy_origin(r.expr), "{label}: copy_origin mismatch");
            assert_eq!(r.is_copy, ast.is_friend_copy(r.expr), "{label}: is_copy mismatch");
            if let Some(orig) = r.copy_origin {
                assert!(r.is_copy, "{label}: copy_origin requires is_copy");
                assert!(
                    pat_exprs.contains(&orig),
                    "{label}: copy e{} ({:?}) origin e{} not in pattern friends",
                    r.expr.raw(),
                    ast.exprs.get(r.expr).kind(),
                    orig.raw()
                );
                assert!(!ast.is_friend_copy(orig), "{label}: transitive copy_origin");
                let n = ast.exprs.get(r.expr);
                if !is_implicit_wrapper(n.kind())
                    && n.loc().is_valid()
                    && let Some(cands) = by_key.get(&(n.loc().to_raw(), n.kind() as u32))
                {
                    let is_name = matches!(n.kind(), ExprKind::DeclRefExpr | ExprKind::MemberExpr);
                    let ok: Vec<ExprId> = cands
                        .iter()
                        .copied()
                        .filter(|&p| {
                            !is_name
                                || same_or_instantiated_from(
                                    ast,
                                    ast.exprs.decl(r.expr),
                                    ast.exprs.decl(p),
                                )
                        })
                        .collect();
                    assert!(
                        ok.is_empty() || ok.contains(&orig),
                        "{label}: imprecise origin e{} -> e{} (same-kind candidates at loc: {ok:?})",
                        r.expr.raw(),
                        orig.raw()
                    );
                }
                total_copies += 1;
                match n.kind() {
                    ExprKind::DependentScopeDeclRefExpr => dep_ref_copies += 1,
                    ExprKind::BinaryOperator => binop_copies += 1,
                    _ => {}
                }
            } else if r.is_copy {
                let n = ast.exprs.get(r.expr);
                if !is_implicit_wrapper(n.kind())
                    && n.loc().is_valid()
                    && let Some(cands) = by_key.get(&(n.loc().to_raw(), n.kind() as u32))
                {
                    let is_name = matches!(n.kind(), ExprKind::DeclRefExpr | ExprKind::MemberExpr);
                    let ok: Vec<ExprId> = cands
                        .iter()
                        .copied()
                        .filter(|&p| {
                            !is_name
                                || same_or_instantiated_from(
                                    ast,
                                    ast.exprs.decl(r.expr),
                                    ast.exprs.decl(p),
                                )
                        })
                        .collect();
                    assert!(
                        ok.is_empty(),
                        "{label}: synthesized copy e{} ({:?}) has compatible same-kind pattern candidates at loc: {ok:?}",
                        r.expr.raw(),
                        n.kind()
                    );
                }
                total_copies += 1;
                synth_copies += 1;
            } else {
                assert!(
                    pat_exprs.contains(&r.expr),
                    "{label}: unaccounted non-copy e{} ({:?}) in inst friend d{}",
                    r.expr.raw(),
                    ast.exprs.get(r.expr).kind(),
                    fd.raw()
                );
            }
        }
    }

    for entry in ast.reachable_expr_entries() {
        if entry.is_copy {
            assert!(
                inst_friend_exprs.contains(&entry.expr),
                "{label}: non-friend expression e{} is marked is_friend_copy",
                entry.expr.raw()
            );
        }
    }

    for p in ast.written_refs.pattern_node_entries(ast) {
        assert_eq!(
            p.is_copy,
            ast.written_refs.pattern_node_is_copy(ast, p.node),
            "{label}: pattern_node_entries mismatch"
        );
        if let Some(e) = p.node.expr() {
            assert_eq!(p.copy_origin, ast.copy_origin(e), "{label}: pattern_node expr mismatch");
            assert_eq!(p.is_copy, ast.is_friend_copy(e), "{label}: pattern_node is_copy mismatch");
        }
    }

    CopySummary {
        pat_friends: pat_friends.len(),
        inst_friends: inst_friends.len(),
        dep_ref_copies,
        binop_copies,
        total_copies,
        synth_copies,
    }
}

const SHARED_HEADER: &str = r"
template <bool, class T> struct EnableIf {};
template <class T> struct EnableIf<true, T> { using type = T; };
template <class T> struct IsChar { static constexpr bool value = false; };
template <> struct IsChar<char> { static constexpr bool value = true; };

template <class C> struct Iter;
template <class C>
typename EnableIf<IsChar<C>::value, int>::type find_it(Iter<C>);

template <class C> struct Iter {
  template <class C2>
  friend typename EnableIf<IsChar<C2>::value, int>::type find_it(Iter<C2>);
};

template <class T> struct Traits {
  static constexpr bool a = true;
  static constexpr bool b = false;
};

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
struct Box {};

template <class U>
  requires (Traits<U>::a | Traits<U>::b)
void fn_or(U);

template <class T> struct Host {
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend struct Box;

  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend void fn_or(U);
};

inline Iter<char> g_ic;
inline Host<int> g_hi;
";

/// WP-5216, spec/pch.md (`FORMAT_VERSION` 329): PCH snapshot restore preserves
/// `ColdExprData::copy_origin` for both already-instantiated header friends
/// and fresh instantiations in the consumer, at both `-fclang-compat=19` and
/// `-fclang-compat=22`.
#[test]
fn pch_snapshot_preserves_friend_copy_origin() {
    for compat in [19, 22] {
        let dir = scratch::scratch(&format!("friend-copy-pch-{compat}"));
        let compat_flag = format!("-fclang-compat={compat}");
        let body = "Iter<int> u_ii;\nHost<long> u_hl;\n";
        std::fs::write(dir.join("h.h"), SHARED_HEADER).unwrap();
        std::fs::write(dir.join("m.cpp"), body).unwrap();

        let _ = run_cli(
            &dir,
            &[
                "-std=c++20",
                &compat_flag,
                "-x",
                "c++-header",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "h.h",
                "-o",
                "h.h.pch",
            ],
        );

        let mut direct_summary = None;
        let mut opts = in_dir(&dir);
        opts.pch_probe = false;
        opts.written_refs = true;
        opts.written_ref_keys = true;
        let r = run_front_end(
            "kiln++",
            &argv(&[
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-include",
                "h.h",
                "m.cpp",
            ]),
            opts,
            |fe| {
                assert_eq!(fe.diags.error_count(), 0);
                direct_summary =
                    Some(inspect_copy_origins(fe.ast, &format!("pch-direct-{compat}")));
            },
        )
        .expect("direct front_end ok");
        assert_eq!(r.errors, 0);

        let direct = direct_summary.unwrap();
        assert_eq!(direct.pat_friends, 3, "compat={compat}");
        assert_eq!(direct.inst_friends, 6, "compat={compat}");
        // 2 Iter instantiations (IsChar<C2>::value) + 2 Host instantiations
        // (Traits<U>::a and Traits<U>::b in Box's head constraint).
        assert_eq!(direct.dep_ref_copies, 6, "compat={compat}");
        // 2 Host instantiations (Box's `|`), while fn_or's head constraint is
        // not materialized.
        assert_eq!(direct.binop_copies, 2, "compat={compat}");

        // Prove real PCH snapshot restore (`-fkiln-pch-snapshot=check`)
        // restores the snapshot and matches direct `-include` verbatim.
        let direct_dump = run_cli(
            &dir,
            &[
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-include",
                "h.h",
                "m.cpp",
            ],
        );
        let (pch_dump, pch_stderr) = run_cli_full(
            &dir,
            &[
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-v",
                "-fkiln-pch-snapshot=check",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.h.pch",
                "m.cpp",
            ],
        );
        assert!(
            pch_stderr.contains("snapshot matches; restoring it"),
            "compat={compat}: expected native PCH snapshot restore:\n{pch_stderr}"
        );
        assert_eq!(pch_dump, direct_dump, "compat={compat}: PCH written-refs dump mismatch");
    }
}

/// WP-5216, spec/modules.md (`IMAGE_VERSION` 209): native BMI module
/// declaration images carry `copy_origins` across both `bodies.exprs`
/// (`sec == 0`, e.g. friend class head constraints) and `texprs` (`sec > 0`,
/// e.g. friend function return-type template arguments) at both
/// `-fclang-compat=19` and `-fclang-compat=22`.
#[test]
fn bmi_image_preserves_friend_copy_origin() {
    let iface = r"
export module friend_copy;

export template <bool, class T> struct EnableIf {};
export template <class T> struct EnableIf<true, T> { using type = T; };
export template <class T> struct IsChar { static constexpr bool value = false; };
export template <> struct IsChar<char> { static constexpr bool value = true; };

export template <class C> struct Iter;
export template <class C>
typename EnableIf<IsChar<C>::value, int>::type find_it(Iter<C>);

export template <class C> struct Iter {
  template <class C2>
  friend typename EnableIf<IsChar<C2>::value, int>::type find_it(Iter<C2>);
};

export template <class T> struct Traits {
  static constexpr bool a = true;
  static constexpr bool b = false;
};

export template <class U>
  requires (Traits<U>::a | Traits<U>::b)
struct Box {};

export template <class U>
  requires (Traits<U>::a | Traits<U>::b)
void fn_or(U);

export template <class T> struct Host {
  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend struct Box;

  template <class U>
    requires (Traits<U>::a | Traits<U>::b)
  friend void fn_or(U);
};

export using CharIter = Iter<char>;
export using IntIter = Iter<int>;
export using IntHost = Host<int>;
export CharIter g_ci;
export IntIter g_ii;
export IntHost g_ih;
";
    let user = r"
import friend_copy;
Iter<short> u_is;
Host<long> u_hl;
";

    for compat in [19, 22] {
        let dir = scratch::scratch(&format!("friend-copy-bmi-{compat}"));
        let compat_flag = format!("-fclang-compat={compat}");
        std::fs::write(dir.join("friend_copy.cppm"), iface).unwrap();
        std::fs::write(dir.join("user.cpp"), user).unwrap();

        let built = Command::new(kilnpp())
            .args([
                "-std=c++20",
                &compat_flag,
                "--precompile",
                "-fkiln-bmi-image-census",
                "friend_copy.cppm",
                "-o",
                "friend_copy.pcm",
            ])
            .current_dir(&*dir)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "compat={compat} precompile failed:\n{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(
            !stderr.contains("no image:"),
            "compat={compat} module interface must emit native declaration image, got:\n{stderr}"
        );

        let mut summary = None;
        let args = argv(&[
            "-std=c++20",
            &compat_flag,
            "-fsyntax-only",
            "-fmodule-file=friend_copy=friend_copy.pcm",
            "user.cpp",
        ]);
        let report = run_front_end("kiln++", &args, in_dir(&dir), |fe| {
            assert_eq!(fe.diags.error_count(), 0);
            summary = Some(inspect_copy_origins(fe.ast, &format!("bmi-import-{compat}")));
        })
        .expect("import front_end ok");
        assert_eq!(report.errors, 0);

        let s = summary.unwrap();
        assert_eq!(s.pat_friends, 3, "compat={compat}");
        // 3 Iter instantiations (char, int imported + short local) +
        // 2 Host instantiations (int imported + long local) * 2 friends = 7.
        assert_eq!(s.inst_friends, 7, "compat={compat}");
        // 3 Iter copies (IsChar<C2>::value) + 2 Host Box copies (Traits<U>::a, Traits<U>::b).
        assert_eq!(s.dep_ref_copies, 7, "compat={compat}");
        // 2 Host Box copies (`|`), while fn_or's head constraint is not materialized.
        assert_eq!(s.binop_copies, 2, "compat={compat}");
        assert!(s.total_copies >= 9, "compat={compat}: {s:?}");
    }
}

/// WP-5216, spec/pch.md (`FORMAT_VERSION` 329): a friend class instantiated in
/// a PCH header whose hidden-friend body (with synthesized condition-variable
/// expressions and local initializers) and friend function template
/// specialization are instantiated in the consumer TU settles identically under
/// native PCH snapshot restore and direct `-include`.
#[test]
#[allow(clippy::too_many_lines)]
fn pch_snapshot_preserves_consumer_instantiated_friend_body() {
    let header = r"
template <class T> struct Box {
  T v;
  friend int run_box(const Box& b) {
    int s = 0;
    while (T w = 0) s += w;
    T t{b.v};
    return s + t;
  }
  template <class U>
  friend int add_box(const Box& b, U u) {
    T x = b.v;
    return x + static_cast<int>(u);
  }
};
inline Box<int> g_bi{1};
";
    let body = r"
int use_boxes() {
  Box<long> b2{2};
  return run_box(g_bi) + add_box(g_bi, 3L) + run_box(b2);
}
";
    for compat in [19, 22] {
        let dir = scratch::scratch(&format!("friend-copy-pch-body-{compat}"));
        let compat_flag = format!("-fclang-compat={compat}");
        std::fs::write(dir.join("h.h"), header).unwrap();
        std::fs::write(dir.join("m.cpp"), body).unwrap();

        let _ = run_cli(
            &dir,
            &[
                "-std=c++20",
                &compat_flag,
                "-x",
                "c++-header",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "h.h",
                "-o",
                "h.h.pch",
            ],
        );

        let mut direct_summary = None;
        let mut opts = in_dir(&dir);
        opts.pch_probe = false;
        opts.written_refs = true;
        opts.written_ref_keys = true;
        let r = run_front_end(
            "kiln++",
            &argv(&[
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-include",
                "h.h",
                "m.cpp",
            ]),
            opts,
            |fe| {
                assert_eq!(fe.diags.error_count(), 0);
                direct_summary =
                    Some(inspect_copy_origins(fe.ast, &format!("pch-body-direct-{compat}")));
            },
        )
        .expect("direct front_end ok");
        assert_eq!(r.errors, 0);

        let direct = direct_summary.unwrap();
        assert!(
            direct.synth_copies >= 2,
            "compat={compat}: expected synthesized condition-var copies in consumer-instantiated friend bodies, got {direct:?}"
        );

        let direct_dump = run_cli(
            &dir,
            &[
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-include",
                "h.h",
                "m.cpp",
            ],
        );
        let (pch_dump, pch_stderr) = run_cli_full(
            &dir,
            &[
                "-std=c++20",
                &compat_flag,
                "-fsyntax-only",
                "-v",
                "-fkiln-pch-snapshot=check",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.h.pch",
                "m.cpp",
            ],
        );
        assert!(
            pch_stderr.contains("snapshot matches; restoring it"),
            "compat={compat}: expected native PCH snapshot restore:\n{pch_stderr}"
        );
        assert_eq!(pch_dump, direct_dump, "compat={compat}: PCH body written-refs dump mismatch");
    }
}

/// WP-5216, spec/modules.md (`IMAGE_VERSION` 209): synthesized friend copies
/// (`is_friend_copy == true`, `copy_origin == None`, encoded as self-edges in
/// `copy_origins`) survive BMI module declaration image export and import.
#[test]
fn bmi_image_preserves_synthesized_friend_copies() {
    let iface = r"
export module friend_synth;

export template <class T> struct Cell {
  T v;
  friend int drain(const Cell& c) {
    int s = 0;
    while (T w = 0) s += w;
    return s + c.v;
  }
};

export inline Cell<int> g_cell{1};
export inline int g_val = drain(g_cell);
";
    let user = r"
import friend_synth;
int use_cell() {
  Cell<long> c2{2};
  return g_val + drain(c2);
}
";
    for compat in [19, 22] {
        let dir = scratch::scratch(&format!("friend-copy-bmi-synth-{compat}"));
        let compat_flag = format!("-fclang-compat={compat}");
        std::fs::write(dir.join("friend_synth.cppm"), iface).unwrap();
        std::fs::write(dir.join("user.cpp"), user).unwrap();

        let built = Command::new(kilnpp())
            .args([
                "-std=c++20",
                &compat_flag,
                "--precompile",
                "-fkiln-bmi-image-census",
                "friend_synth.cppm",
                "-o",
                "friend_synth.pcm",
            ])
            .current_dir(&*dir)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "compat={compat} precompile failed:\n{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let stderr = String::from_utf8_lossy(&built.stderr);
        assert!(
            !stderr.contains("no image:"),
            "compat={compat} module interface must emit native declaration image, got:\n{stderr}"
        );

        let mut summary = None;
        let args = argv(&[
            "-std=c++20",
            &compat_flag,
            "-fsyntax-only",
            "-fmodule-file=friend_synth=friend_synth.pcm",
            "user.cpp",
        ]);
        let report = run_front_end("kiln++", &args, in_dir(&dir), |fe| {
            assert_eq!(fe.diags.error_count(), 0);
            summary = Some(inspect_copy_origins(fe.ast, &format!("bmi-synth-{compat}")));
        })
        .expect("import front_end ok");
        assert_eq!(report.errors, 0);

        let s = summary.unwrap();
        assert_eq!(s.pat_friends, 1, "compat={compat}");
        assert_eq!(s.inst_friends, 2, "compat={compat}");
        assert!(
            s.synth_copies >= 2,
            "compat={compat}: expected synthesized copies from both imported and local Cell friends, got {s:?}"
        );
    }
}
