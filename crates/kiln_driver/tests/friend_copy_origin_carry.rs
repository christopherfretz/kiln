//! End-to-end verification of `Ast::copy_origin`, `ReachableExpr`, and
//! `PatternNodeEntry` (WP-5216) across:
//! - PCH snapshots (`FORMAT_VERSION` 329);
//! - BMI module declaration images (`IMAGE_VERSION` 209).
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::RawId;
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
}

fn inspect_copy_origins(ast: &Ast, label: &str) -> CopySummary {
    let orphans = ast.unreachable_exprs();
    assert!(
        orphans.len() <= 1,
        "{label}: unexpected unreachable exprs (expected at most the EnableIf<true, T> eval-only literal): {orphans:?}"
    );
    for &e in &orphans {
        assert!(
            ast.copy_origin(e).is_none(),
            "{label}: orphaned friend copy e{} -> {:?}",
            e.raw(),
            ast.copy_origin(e)
        );
    }
    let mut pat_friends = Vec::new();
    let mut inst_friends = Vec::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.kind() != DeclKind::Friend {
            continue;
        }
        let is_pat = n.ctx().is_some_and(|c| ast.decls.get(c).has(DeclFlags::DEPENDENT_CTX));
        if is_pat {
            pat_friends.push(d);
        } else {
            inst_friends.push(d);
        }
    }

    let mut pat_exprs = BTreeSet::new();
    for &fd in &pat_friends {
        for r in ast.decl_reachable_exprs(fd) {
            assert!(!r.is_copy, "{label}: pattern friend d{} has copy e{}", fd.raw(), r.expr.raw());
            pat_exprs.insert(r.expr);
        }
    }

    let mut dep_ref_copies = 0usize;
    let mut binop_copies = 0usize;
    let mut total_copies = 0usize;
    for &fd in &inst_friends {
        for r in ast.decl_reachable_exprs(fd) {
            assert_eq!(r.copy_origin, ast.copy_origin(r.expr), "{label}: copy_origin mismatch");
            assert_eq!(r.is_copy, r.copy_origin.is_some(), "{label}: is_copy mismatch");
            if let Some(orig) = r.copy_origin {
                assert!(
                    pat_exprs.contains(&orig),
                    "{label}: copy e{} ({:?}) origin e{} not in pattern friends",
                    r.expr.raw(),
                    ast.exprs.get(r.expr).kind(),
                    orig.raw()
                );
                assert!(ast.copy_origin(orig).is_none(), "{label}: transitive copy_origin");
                total_copies += 1;
                match ast.exprs.get(r.expr).kind() {
                    ExprKind::DependentScopeDeclRefExpr => dep_ref_copies += 1,
                    ExprKind::BinaryOperator => binop_copies += 1,
                    _ => {}
                }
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

    for p in ast.written_refs.pattern_node_entries(ast) {
        assert_eq!(p.is_copy, p.copy_origin.is_some(), "{label}: pattern_node_entries mismatch");
        if let Some(e) = p.node.expr() {
            assert_eq!(p.copy_origin, ast.copy_origin(e), "{label}: pattern_node expr mismatch");
        }
    }

    CopySummary {
        pat_friends: pat_friends.len(),
        inst_friends: inst_friends.len(),
        dep_ref_copies,
        binop_copies,
        total_copies,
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
