//! End-to-end verification of `Ast::local_index` (WP-4833) across:
//! - libstdc++ `std::map<int, int>::emplace(1, 2)` (pattern and `<int, int>`
//!   instantiation agree on the holding decomposition var's `local_index` and
//!   `decomp_bindings` position, and `-fkiln-dump-written-refs` prints
//!   `__a[local=0.0]` in the `__usable_key` default-arg key);
//! - PCH snapshots (`FORMAT_VERSION` 276);
//! - BMI module declaration images (`IMAGE_VERSION` 183).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ids::DeclId;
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

fn decl_name(ast: &Ast, d: DeclId) -> String {
    ast.decls
        .get(d)
        .name()
        .as_ident()
        .map_or_else(String::new, |s| ast.symbols().as_str(s).to_owned())
}

type FnLocals = (bool, Vec<(String, Option<u32>)>);

fn collect_fn_locals(ast: &Ast, fn_name: &str) -> Vec<FnLocals> {
    let mut out = Vec::new();
    for f in ast.decls.ids() {
        let n = ast.decls.get(f);
        if !n.kind().is_function() || decl_name(ast, f) != fn_name {
            continue;
        }
        let is_spec = ast.spec_info(f).is_some();
        let vars: Vec<(String, Option<u32>)> = ast
            .decls
            .ids()
            .filter(|&d| {
                let dn = ast.decls.get(d);
                dn.kind() == DeclKind::Var && dn.ctx() == Some(f) && !dn.has(DeclFlags::IMPLICIT)
            })
            .map(|d| {
                let label = if ast.decls.is_decomposition(d) {
                    "<decomp>".to_owned()
                } else {
                    decl_name(ast, d)
                };
                (label, ast.local_index(d))
            })
            .collect();
        if !vars.is_empty() {
            out.push((is_spec, vars));
        }
    }
    out
}

/// `[dcl.struct.bind]`, `[temp.inst]`: libstdc++ `std::map<int, int>::emplace`
/// keeps identical `(local_index, decomp_bindings pos)` for `__a` across
/// pattern and instantiation, and prints `__a[local=N.P]` in the written-refs
/// substitution key header.
#[test]
fn libstdcxx_map_emplace_local_index_matches_pattern_and_instantiation() {
    let dir = scratch::scratch("local-index-map-emplace");
    let src = "#include <map>\nstd::map<int,int> m;\nvoid f() { m.emplace(1, 2); }\n";
    let main = dir.join("main.cpp");
    std::fs::write(&main, src).unwrap();

    let mut opts = in_dir(&dir);
    opts.written_refs = true;
    opts.written_ref_keys = true;

    let mut pat_decomp_id: Option<(Option<u32>, usize)> = None;
    let mut inst_decomp_id: Option<(Option<u32>, usize)> = None;
    let mut dump = String::new();

    let args = argv(&["-std=c++20", "-fsyntax-only", "-fkiln-written-ref-keys", "main.cpp"]);
    let report = run_front_end("kiln++", &args, opts, |fe| {
        assert_eq!(fe.diags.error_count(), 0, "unexpected errors compiling <map> repro");
        let ast = fe.ast;
        dump = ast.written_refs.dump(ast, fe.sm, fe.main_file);

        // Find every BindingDecl named `__a` inside `std::map::emplace` (pattern & instantiation).
        for b in ast.decls.ids() {
            let bn = ast.decls.get(b);
            if bn.kind() != DeclKind::Binding || decl_name(ast, b) != "__a" {
                continue;
            }
            let Some(func) = bn.ctx() else { continue };
            if decl_name(ast, func) != "emplace" {
                continue;
            }
            assert_eq!(ast.local_index(b), None, "BindingDecl itself must return None");
            let decomp = ast.decls.binding_decomp(b).expect("binding has holding decomp var");
            let idx = ast.local_index(decomp);
            let pos = ast
                .lists
                .iter::<DeclId>(ast.decls.decomp_bindings(decomp).unwrap())
                .position(|x| x == b)
                .expect("binding in decomp_bindings");
            if ast.spec_info(func).is_some() {
                inst_decomp_id = Some((idx, pos));
            } else {
                pat_decomp_id = Some((idx, pos));
            }
        }
    })
    .expect("front_end succeeded");
    assert_eq!(report.errors, 0);

    let pat = pat_decomp_id.expect("found pattern __a in std::map::emplace");
    let inst = inst_decomp_id.expect("found instantiated __a in std::map<int,int>::emplace");
    assert!(pat.0.is_some(), "holding decomposition var must have Some(local_index)");
    assert_eq!(pat, inst, "pattern and instantiation must share identical (local_index, pos)");
    let expected_tag = format!("::__a[local={}.{}])", pat.0.unwrap(), pat.1);
    assert!(
        dump.contains("__usable_key") && dump.contains(&expected_tag),
        "expected __usable_key key containing `{expected_tag}` in written-refs dump"
    );
}

fn run_cli(dir: &Path, args: &[&str]) -> String {
    let out =
        Command::new(kilnpp()).args(args).current_dir(dir).stdin(Stdio::null()).output().unwrap();
    assert!(
        out.status.success(),
        "kiln++ {args:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// `[basic.scope.block]`, `[stmt.if]`, `[dcl.struct.bind]`, `[temp.inst]`:
/// PCH snapshot save/restore (`-fkiln-pch-snapshot=check`) preserves
/// `Ast::local_index` across `if constexpr` branches and structured bindings
/// and produces a written-refs dump identical to direct `-include`.
#[test]
fn pch_snapshot_preserves_local_index_and_written_ref_keys() {
    let dir = scratch::scratch("local-index-pch");
    let header = r"
struct Fixed { using type = int; };
template <class T, class F = Fixed, class D = typename F::type> struct Key {};
struct Pair { int a; int b; };

template <bool B, class T>
int tmpl(T p) {
  int first = 1;
  if constexpr (B) {
    int only_true = 2;
    first += only_true;
  } else {
    int only_false = 3;
    first += only_false;
  }
  auto [ka, kb] = p;
  Key<decltype(ka)> k;
  (void)k;
  int tail = first + ka + kb;
  return tail;
}
";
    let body = "int run() { return tmpl<true>(Pair{4, 5}) + tmpl<false>(Pair{6, 7}); }\n";
    std::fs::write(dir.join("h.h"), header).unwrap();
    std::fs::write(dir.join("m.cpp"), body).unwrap();

    // Build PCH snapshot with written-refs + keys enabled (matching the consumer).
    let _ = run_cli(
        &dir,
        &[
            "-std=c++20",
            "-x",
            "c++-header",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "h.h",
            "-o",
            "h.h.pch",
        ],
    );

    // Direct front-end AST inspection (with pch_probe off so h.h.pch is not auto-loaded).
    let mut direct_locals = Vec::new();
    let mut opts = in_dir(&dir);
    opts.pch_probe = false;
    opts.written_refs = true;
    opts.written_ref_keys = true;
    let r = run_front_end(
        "kiln++",
        &argv(&[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-include",
            "h.h",
            "m.cpp",
        ]),
        opts,
        |fe| {
            assert_eq!(fe.diags.error_count(), 0);
            direct_locals = collect_fn_locals(fe.ast, "tmpl");
        },
    )
    .expect("direct front_end ok");
    assert_eq!(r.errors, 0);
    assert_eq!(direct_locals.len(), 3, "pattern + 2 instantiations");

    // Verify PCH snapshot restore + `-fkiln-pch-snapshot=check` matches direct `-include` verbatim.
    let direct_dump = run_cli(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include",
            "h.h",
            "m.cpp",
        ],
    );
    let pch_dump = run_cli(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-pch-snapshot=check",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "-include-pch",
            "h.h.pch",
            "m.cpp",
        ],
    );

    assert_eq!(pch_dump, direct_dump, "PCH written-refs dump must match direct parse");
    assert!(pch_dump.contains("::ka[local=3.0])"), "missing local tag in dump:\n{pch_dump}");
}

/// `[module.unit]`, `[stmt.if]`, `[dcl.struct.bind]`, `[temp.inst]`: native
/// BMI module declaration images preserve `Ast::local_index` across module
/// export/import for template patterns and instantiations with `if constexpr`
/// branches and structured bindings.
#[test]
fn bmi_image_preserves_local_index_across_module_import() {
    let dir = scratch::scratch("local-index-bmi");
    let iface = r"
export module local_idx;

export struct Pair { int a; int b; };

export template <bool B, class T>
int mod_tmpl(T p) {
  int first = 1;
  if constexpr (B) {
    int only_true = 2;
    first += only_true;
  } else {
    int only_false = 3;
    first += only_false;
  }
  auto [ka, kb] = p;
  int tail = first + ka + kb;
  return tail;
}
";
    let user = r"
import local_idx;
int run() {
  return mod_tmpl<true>(Pair{4, 5}) + mod_tmpl<false>(Pair{6, 7});
}
";
    std::fs::write(dir.join("local_idx.cppm"), iface).unwrap();
    std::fs::write(dir.join("user.cpp"), user).unwrap();

    // Compile module interface with native module declaration image.
    let built = Command::new(kilnpp())
        .args([
            "-std=c++20",
            "--precompile",
            "-fkiln-bmi-image-census",
            "local_idx.cppm",
            "-o",
            "local_idx.pcm",
        ])
        .current_dir(&*dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "module precompile failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(
        !stderr.contains("no image:"),
        "module interface must emit native image, got:\n{stderr}"
    );

    let mut locals = Vec::new();
    let args =
        argv(&["-std=c++20", "-fsyntax-only", "-fmodule-file=local_idx=local_idx.pcm", "user.cpp"]);
    let report = run_front_end("kiln++", &args, in_dir(&dir), |fe| {
        assert_eq!(fe.diags.error_count(), 0);
        locals = collect_fn_locals(fe.ast, "mod_tmpl");
    })
    .expect("import front_end ok");
    assert_eq!(report.errors, 0);

    assert_eq!(locals.len(), 3, "expected imported pattern + 2 specializations: {locals:?}");
    let pat = locals.iter().find(|(is_spec, _)| !*is_spec).unwrap();
    assert_eq!(
        pat.1,
        vec![
            ("first".to_owned(), Some(0)),
            ("only_true".to_owned(), Some(1)),
            ("only_false".to_owned(), Some(2)),
            ("<decomp>".to_owned(), Some(3)),
            ("tail".to_owned(), Some(4)),
        ]
    );
    let mut saw_true = false;
    let mut saw_false = false;
    for (_, vars) in locals.iter().filter(|(is_spec, _)| *is_spec) {
        if vars.iter().any(|(n, _)| n == "only_true") {
            saw_true = true;
            assert_eq!(
                *vars,
                vec![
                    ("first".to_owned(), Some(0)),
                    ("only_true".to_owned(), Some(1)),
                    ("<decomp>".to_owned(), Some(3)),
                    ("tail".to_owned(), Some(4)),
                ]
            );
        } else {
            saw_false = true;
            assert_eq!(
                *vars,
                vec![
                    ("first".to_owned(), Some(0)),
                    ("only_false".to_owned(), Some(2)),
                    ("<decomp>".to_owned(), Some(3)),
                    ("tail".to_owned(), Some(4)),
                ]
            );
        }
    }
    assert!(saw_true && saw_false);
}
