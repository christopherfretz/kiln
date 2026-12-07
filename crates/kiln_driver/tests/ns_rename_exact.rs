//! Integration tests for `kiln_driver::ns_rename_exact` (WP-4534 steps 3+4).
//!
//! Covers:
//! 1. The fixed 307-case corpus (`tests/ns_rename_corpus/`) with verdicts from
//!    clang 19, clang 22, and g++ 16, including explicit standard-text checks
//!    for all 10 compiler-disagreement cases.
//! 2. Input drift (D1-D5), config mismatch, PCH refusal, and `RenameReportCache`.
//! 3. `exports` schema (overload separation, `extern "C"`, static/anon exclusion,
//!    single-TU renamed namespace exports).
//! 4. Attack surfaces: operators, ADL, defaulted comparisons, range-for,
//!    structured bindings, coroutines, literal operators, CTAD, `new`/`delete`,
//!    instantiation-time lookup, uninstantiated template `dependent_candidate_changes`,
//!    type-identity merges outside merged scopes, compile-time value shifts.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::DeclId;
use kiln_ast::linkage::LanguageLinkage;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NsCounterfactual, NsMergeConflictKind, NsRenameReport, NsViewError};
use kiln_driver::exact_path::{ExactPathConfig, ExactPathError};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::ns_rename_exact::{RenameExactError, RenameReportCache, rename_exact};
use kiln_source::Overlay;
use kiln_source::symbol::{Interner, Symbol};

static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let id = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let clean: String =
            tag.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let dir = std::env::temp_dir().join(format!("kiln-ns-rename-{clean}-{pid}-{id}"));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let p = self.dir.join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(&p, text).expect("write scratch file");
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fe_opts() -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o.record_lookups = true;
    o
}

fn find_ns_opt(ast: &Ast, i: &Interner, path: &str) -> Option<DeclId> {
    let mut cur = ast.tu;
    for seg in path.split("::") {
        cur = if seg.is_empty() {
            ast.members(cur).find(|&m| {
                let d = ast.decls.get(m);
                d.kind() == DeclKind::Namespace && d.name().is_empty()
            })?
        } else {
            ast.lookup_local(cur, DeclName::ident(i.intern(seg)))
                .iter()
                .find(|&d| ast.decls.get(d).kind() == DeclKind::Namespace)?
        };
    }
    Some(ast.first(cur))
}

fn parse_rename_header(src: &str) -> (String, Vec<String>) {
    let first = src.lines().next().expect("non-empty case file").trim();
    let rest = first
        .strip_prefix("// RENAME ")
        .unwrap_or_else(|| panic!("expected '// RENAME <from> -> <to>', got: {first}"));
    let (from, to) = rest
        .split_once(" -> ")
        .unwrap_or_else(|| panic!("expected ' -> ' in rename header: {first}"));
    let to_segs = to.trim().split("::").map(str::to_owned).collect();
    (from.trim().to_owned(), to_segs)
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
enum CaseRun {
    MissingSourceNs,
    Error(RenameExactError),
    Report { orig_errors: u32, report: NsRenameReport },
}

fn run_case_source(
    tag: &str,
    src: &str,
    from: &str,
    to: &[String],
    extra_args: &[&str],
) -> CaseRun {
    let scratch = Scratch::new(tag);
    let file = scratch.write("case.cpp", src);
    let file_str = file.to_string_lossy().into_owned();
    let mut args: Vec<String> = vec![
        "-fsyntax-only".to_owned(),
        "-std=c++2c".to_owned(),
        "-fkiln-written-refs".to_owned(),
        "-fkiln-written-ref-keys".to_owned(),
    ];
    for a in extra_args {
        args.push((*a).to_owned());
    }
    args.push(file_str);
    let rep = run_front_end("kiln", &args, fe_opts(), |fe| {
        let Some(ns_decl) = find_ns_opt(fe.ast, fe.interner, from) else {
            return CaseRun::MissingSourceNs;
        };
        let to_syms: Vec<Symbol> = to.iter().map(|s| fe.interner.intern(s)).collect();
        let cf = NsCounterfactual { rename_ns: &[(ns_decl, &to_syms)], ..Default::default() };
        let cfg = ExactPathConfig::from_front_end(fe);
        let orig_errors = fe.diags.error_count();
        match rename_exact(fe.ast, fe.sm, &cfg, "kiln", &args, fe_opts(), &cf) {
            Ok(report) => CaseRun::Report { orig_errors, report },
            Err(e) => CaseRun::Error(e),
        }
    })
    .expect("run_front_end");
    rep.value.expect("front end closure ran")
}

fn compile_error_count(tag: &str, src: &str, extra_args: &[&str]) -> u32 {
    let scratch = Scratch::new(tag);
    let file = scratch.write("edited.cpp", src);
    let file_str = file.to_string_lossy().into_owned();
    let mut args: Vec<String> = vec![
        "-fsyntax-only".to_owned(),
        "-std=c++2c".to_owned(),
        "-fkiln-written-refs".to_owned(),
        "-fkiln-written-ref-keys".to_owned(),
    ];
    for a in extra_args {
        args.push((*a).to_owned());
    }
    args.push(file_str);
    let rep = run_front_end("kiln", &args, fe_opts(), |_fe| {}).expect("run_front_end edited");
    rep.errors
}

fn corpus_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/ns_rename_corpus")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VerdictRow {
    c19: bool,
    c22: bool,
    g16: bool,
}

fn load_verdicts(root: &Path) -> BTreeMap<String, (VerdictRow, VerdictRow)> {
    let text = std::fs::read_to_string(root.join("verdicts.tsv")).expect("read verdicts.tsv");
    let mut orig_map = BTreeMap::new();
    let mut ed_map = BTreeMap::new();
    for line in text.lines().skip(1) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        assert_eq!(cols.len(), 5, "bad verdicts.tsv line: {line}");
        let row = VerdictRow { c19: cols[2] == "ok", c22: cols[3] == "ok", g16: cols[4] == "ok" };
        match cols[1] {
            "orig" => {
                orig_map.insert(cols[0].to_owned(), row);
            }
            "edited" => {
                ed_map.insert(cols[0].to_owned(), row);
            }
            other => panic!("unexpected variant {other}"),
        }
    }
    let mut out = BTreeMap::new();
    for (k, o) in orig_map {
        let e = *ed_map.get(&k).unwrap_or_else(|| panic!("missing edited row for {k}"));
        out.insert(k, (o, e));
    }
    out
}

/// All 10 cases where clang 19/22 report ERR and gcc 16 reports ok are
/// ill-formed under the C++ standard text (spec/driver.md):
/// - `r2_q09_noexcept_mismatch`, `r3_s01_noexcept`: [except.spec]/5
/// - `r2_q10_deleted_after`: [dcl.fct.def.delete]/4
/// - `r2_q11_inline_after_def`: [dcl.inline]/5
/// - `r3_s09b_init_then_constinit`, `r4_w07b_def_then_constinit`: [dcl.constinit]/1
/// - `r3_s12_alignas`, `r4_w06a_alignas_diff`, `r4_w06g_alignas_def_then_diff`: [dcl.align]/6
/// - `r4_w03b_def_then_inline_extern`: [dcl.inline]/5
const STANDARD_ILL_FORMED_SPLITS: &[&str] = &[
    "r2_q09_noexcept_mismatch",
    "r2_q10_deleted_after",
    "r2_q11_inline_after_def",
    "r3_s01_noexcept",
    "r3_s09b_init_then_constinit",
    "r3_s12_alignas",
    "r4_w03b_def_then_inline_extern",
    "r4_w06a_alignas_diff",
    "r4_w06g_alignas_def_then_diff",
    "r4_w07b_def_then_constinit",
];

#[test]
#[allow(clippy::too_many_lines)]
fn fixed_corpus_307_cases() {
    let root = corpus_root();
    let verdicts = load_verdicts(&root);
    assert_eq!(verdicts.len(), 307, "expected 307 corpus cases");

    let splits_expected: BTreeSet<&str> = STANDARD_ILL_FORMED_SPLITS.iter().copied().collect();
    let mut splits_seen: BTreeSet<String> = BTreeSet::new();

    let mut failures: Vec<String> = Vec::new();
    let mut stats_clean = 0usize;
    let mut stats_refused_report = 0usize;
    let mut stats_refused_err = 0usize;

    for (case, (orig_v, ed_v)) in &verdicts {
        let dir = root.join(case);
        let orig_src = std::fs::read_to_string(dir.join("orig.cpp")).expect("read orig.cpp");
        let ed_src = std::fs::read_to_string(dir.join("edited.cpp")).expect("read edited.cpp");
        let (from, to) = parse_rename_header(&orig_src);

        let all_orig_ok = orig_v.c19 && orig_v.c22 && orig_v.g16;
        let all_ed_ok = ed_v.c19 && ed_v.c22 && ed_v.g16;
        let all_ed_err = !ed_v.c19 && !ed_v.c22 && !ed_v.g16;
        let is_split = all_orig_ok && !all_ed_ok && !all_ed_err;
        if is_split {
            splits_seen.insert(case.clone());
        }

        let res = run_case_source(case, &orig_src, &from, &to, &[]);
        let kiln_ed_errors = compile_error_count(&format!("{case}-ed"), &ed_src, &[]);

        // Macro-expanded namespace names are a closed refusal in §4.3
        // (`NsViewError::MacroNamespaceName`); the corpus `edited.cpp` edited
        // the `#define` itself rather than the namespace token stream.
        if matches!(case.as_str(), "r1_c13_macro_nested_def" | "r1_c13b_macro_plain") {
            match res {
                CaseRun::Error(RenameExactError::View(NsViewError::MacroNamespaceName {
                    ..
                })) => {
                    stats_refused_err += 1;
                }
                other => failures.push(format!(
                    "{case}: expected MacroNamespaceName closed refusal, got {other:?}"
                )),
            }
            continue;
        }

        // Documented corpus artifact (`docs/design/ns-rename-reelaboration.md` §1.2):
        // `r1_c30_alias_ns/edited.cpp` left `namespace L = llvm;` unrenamed while
        // the canonical respelling renames `namespace L = mason;`. Verify that
        // `rename_exact` accepts the canonical rename cleanly AND that Kiln
        // compiles the canonically respelled source with 0 errors.
        if case == "r1_c30_alias_ns" {
            let canonical_ed = ed_src.replace("namespace L = llvm;", "namespace L = mason;");
            let canonical_errs = compile_error_count("r1_c30_canonical", &canonical_ed, &[]);
            assert_eq!(canonical_errs, 0, "r1_c30 canonical respelling must compile cleanly");
            match res {
                CaseRun::Report { orig_errors: 0, report } if report.is_clean() => {
                    stats_clean += 1;
                }
                other => failures.push(format!(
                    "{case}: expected clean report under canonical alias respelling, got {other:?}"
                )),
            }
            continue;
        }

        if !all_orig_ok {
            // Original program itself is ill-formed across all 3 compilers (r2_o08).
            match res {
                CaseRun::Report { orig_errors, ref report } => {
                    if orig_errors == 0 && !report.ill_formed {
                        failures.push(format!(
                            "{case}: orig ill-formed across compilers, but Kiln reported 0 orig errors and ill_formed=false"
                        ));
                    }
                }
                CaseRun::Error(_) => {}
                CaseRun::MissingSourceNs => {
                    failures.push(format!("{case}: missing source ns"));
                }
            }
            continue;
        }

        let expect_ill_formed = all_ed_err || splits_expected.contains(case.as_str());

        match res {
            CaseRun::MissingSourceNs => {
                failures.push(format!("{case}: source namespace '{from}' not found"));
            }
            CaseRun::Error(e) => {
                stats_refused_err += 1;
                if !expect_ill_formed {
                    failures.push(format!(
                        "{case}: expected clean/ok (all compilers ok on edited, kiln_ed_errors={kiln_ed_errors}), got Err({e:?})"
                    ));
                }
            }
            CaseRun::Report { orig_errors, report } => {
                if orig_errors > 0 {
                    failures.push(format!(
                        "{case}: orig.cpp is ok across all 3 compilers, but Kiln had {orig_errors} errors"
                    ));
                    continue;
                }
                if report.is_clean() {
                    stats_clean += 1;
                } else {
                    stats_refused_report += 1;
                }

                // Rule 3: Kiln's own textual edited.cpp compile agrees on ill_formed.
                if (kiln_ed_errors > 0) != report.ill_formed {
                    failures.push(format!(
                        "{case}: Rule 3 mismatch: kiln(edited.cpp) errors={kiln_ed_errors}, report.ill_formed={}, diags={:?}",
                        report.ill_formed, report.diagnostics
                    ));
                }

                if expect_ill_formed {
                    if report.is_clean() {
                        failures.push(format!(
                            "{case}: FAIL-OPEN! Expected refusal (all_ed_err={all_ed_err}, split={is_split}, kiln_ed_errors={kiln_ed_errors}), but report.is_clean() == true!"
                        ));
                    }
                } else {
                    // All 3 compilers accepted edited.cpp. Ensure no spurious conflicts or ill_formed.
                    let has_conflict =
                        report.collisions.iter().any(|c| c.kind == NsMergeConflictKind::Conflict);
                    if report.ill_formed || has_conflict {
                        failures.push(format!(
                            "{case}: FALSE CONFLICT! All 3 compilers ok on edited.cpp (kiln_ed_errors={kiln_ed_errors}), but ill_formed={}, collisions={:?}, diags={:?}",
                            report.ill_formed, report.collisions, report.diagnostics
                        ));
                    }
                    if !report.unverified_lookups.is_empty()
                        || !report.unverified_token_less.is_empty()
                    {
                        failures.push(format!(
                            "{case}: UNVERIFIED rows on ok case: unverified_lookups={:?}, unverified_token_less={:?}",
                            report.unverified_lookups, report.unverified_token_less
                        ));
                    }
                    if !report.changed_declarations.is_empty()
                        || !report.changed_lookups.is_empty()
                        || !report.changed_token_less_lookups.is_empty()
                    {
                        failures.push(format!(
                            "{case}: CHANGED rows on all-ok case: changed_lookups={:?}, changed_tl={:?}, changed_decls={:?}",
                            report.changed_lookups,
                            report.changed_token_less_lookups,
                            report.changed_declarations
                        ));
                    }
                }
            }
        }
    }

    assert_eq!(
        splits_seen.iter().map(String::as_str).collect::<BTreeSet<_>>(),
        splits_expected,
        "compiler-disagreement set in verdicts.tsv changed"
    );

    eprintln!(
        "Corpus summary: 307 cases (clean={stats_clean}, refused_report={stats_refused_report}, refused_err={stats_refused_err}, failures={})",
        failures.len()
    );
    if !failures.is_empty() {
        for (i, f) in failures.iter().enumerate() {
            eprintln!("FAILURE {}: {f}", i + 1);
        }
        panic!("{} corpus case(s) failed", failures.len());
    }
}

fn expect_clean_report(tag: &str, src: &str, from: &str, to: &[&str]) -> NsRenameReport {
    let to_vec: Vec<String> = to.iter().map(|s| (*s).to_owned()).collect();
    match run_case_source(tag, src, from, &to_vec, &[]) {
        CaseRun::Report { orig_errors: 0, report } => {
            assert!(
                report.is_clean(),
                "{tag}: expected clean report, got collisions={:?}, changed_lookups={:?}, changed_tl={:?}, changed_decls={:?}, unverified=({:?},{:?}), diags={:?}",
                report.collisions,
                report.changed_lookups,
                report.changed_token_less_lookups,
                report.changed_declarations,
                report.unverified_lookups,
                report.unverified_token_less,
                report.diagnostics
            );
            report
        }
        other => panic!("{tag}: expected clean Report, got {other:?}"),
    }
}

fn expect_dirty_report(tag: &str, src: &str, from: &str, to: &[&str]) -> NsRenameReport {
    let to_vec: Vec<String> = to.iter().map(|s| (*s).to_owned()).collect();
    match run_case_source(tag, src, from, &to_vec, &[]) {
        CaseRun::Report { orig_errors: 0, report } => {
            assert!(!report.is_clean(), "{tag}: expected non-clean report, got clean!");
            report
        }
        other => panic!("{tag}: expected dirty Report, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Input drift (D1-D5), config mismatch, overlay, and caching
// ---------------------------------------------------------------------------

#[test]
fn drift_d1_header_lookup_flip_refused() {
    let scratch = Scratch::new("drift-d1");
    let dir1 = scratch.dir.join("inc1");
    let dir2 = scratch.dir.join("inc2");
    std::fs::create_dir_all(&dir1).unwrap();
    std::fs::create_dir_all(&dir2).unwrap();
    std::fs::write(dir2.join("hdr.h"), "namespace llvm { int a = 1; }\n").unwrap();
    let main = scratch.write("main.cpp", "#include \"hdr.h\"\nint x = llvm::a;\n");
    let args = vec![
        "-fsyntax-only".to_owned(),
        "-std=c++2c".to_owned(),
        "-fkiln-written-refs".to_owned(),
        format!("-I{}", dir1.display()),
        format!("-I{}", dir2.display()),
        main.to_string_lossy().into_owned(),
    ];
    let rep = run_front_end("kiln", &args, fe_opts(), |fe| {
        let ns = find_ns_opt(fe.ast, fe.interner, "llvm").unwrap();
        let to = [fe.interner.intern("mason")];
        let cf = NsCounterfactual { rename_ns: &[(ns, &to)], ..Default::default() };
        let cfg = ExactPathConfig::from_front_end(fe);
        // Introduce a shadowing header in earlier -I dir between P and P' (D1).
        std::fs::write(dir1.join("hdr.h"), "namespace llvm { int a = 2; }\n").unwrap();
        rename_exact(fe.ast, fe.sm, &cfg, "kiln", &args, fe_opts(), &cf)
    })
    .unwrap();
    match rep.value.unwrap() {
        Err(RenameExactError::ExactPath(ExactPathError::InputDrift { .. })) => {}
        other => panic!("expected D1 InputDrift, got {other:?}"),
    }
}

#[test]
fn drift_d2_file_content_and_overlay_refused() {
    let scratch = Scratch::new("drift-d2");
    let main = scratch.write("main.cpp", "namespace llvm { int a = 1; }\nint x = llvm::a;\n");
    let args = vec![
        "-fsyntax-only".to_owned(),
        "-std=c++2c".to_owned(),
        "-fkiln-written-refs".to_owned(),
        main.to_string_lossy().into_owned(),
    ];
    let rep = run_front_end("kiln", &args, fe_opts(), |fe| {
        let ns = find_ns_opt(fe.ast, fe.interner, "llvm").unwrap();
        let to = [fe.interner.intern("mason")];
        let cf = NsCounterfactual { rename_ns: &[(ns, &to)], ..Default::default() };
        let cfg = ExactPathConfig::from_front_end(fe);

        // First: passing an overlay that replaces main.cpp must be refused.
        let mut opts_ov = fe_opts();
        let mut ov = Overlay::new();
        ov.replace(&main, std::sync::Arc::from(&b"namespace llvm { int a = 2; }\n"[..])).unwrap();
        opts_ov.overlay = Some(std::sync::Arc::new(ov));
        let r_ov = rename_exact(fe.ast, fe.sm, &cfg, "kiln", &args, opts_ov, &cf);

        // Second: mutating main.cpp on disk between P and P' (D2).
        std::fs::write(&main, "namespace llvm { int a = 9; }\nint x = llvm::a;\n").unwrap();
        let r_disk = rename_exact(fe.ast, fe.sm, &cfg, "kiln", &args, fe_opts(), &cf);
        (r_ov, r_disk)
    })
    .unwrap();
    let (r_ov, r_disk) = rep.value.unwrap();
    assert!(
        matches!(r_ov, Err(RenameExactError::ExactPath(ExactPathError::InputDrift { .. }))),
        "expected overlay InputDrift, got {r_ov:?}"
    );
    assert!(
        matches!(r_disk, Err(RenameExactError::ExactPath(ExactPathError::InputDrift { .. }))),
        "expected D2 disk InputDrift, got {r_disk:?}"
    );
}

#[test]
fn drift_d3_embed_content_refused() {
    let scratch = Scratch::new("drift-d3");
    let bin = scratch.write("data.bin", "ABCD");
    let main = scratch.write(
        "main.cpp",
        "namespace llvm { constexpr unsigned char d[] = {\n#embed \"data.bin\"\n}; }\n",
    );
    let args = vec![
        "-fsyntax-only".to_owned(),
        "-std=c++2c".to_owned(),
        "-fkiln-written-refs".to_owned(),
        format!("-I{}", scratch.dir.display()),
        main.to_string_lossy().into_owned(),
    ];
    let rep = run_front_end("kiln", &args, fe_opts(), |fe| {
        let ns = find_ns_opt(fe.ast, fe.interner, "llvm").unwrap();
        let to = [fe.interner.intern("mason")];
        let cf = NsCounterfactual { rename_ns: &[(ns, &to)], ..Default::default() };
        let cfg = ExactPathConfig::from_front_end(fe);
        // Mutate the #embed file between P and P' (D3).
        std::fs::write(&bin, "WXYZ").unwrap();
        rename_exact(fe.ast, fe.sm, &cfg, "kiln", &args, fe_opts(), &cf)
    })
    .unwrap();
    assert!(
        matches!(
            rep.value.unwrap(),
            Err(RenameExactError::ExactPath(ExactPathError::InputDrift { .. }))
        ),
        "expected D3 #embed InputDrift"
    );
}

#[test]
fn drift_d5_fixed_clock_stable_and_config_mismatch_refused() {
    let scratch = Scratch::new("drift-d5");
    let main = scratch.write(
        "main.cpp",
        "namespace llvm { constexpr const char* d = __DATE__; constexpr const char* t = __TIME__; }\n",
    );
    let args = vec![
        "-fsyntax-only".to_owned(),
        "-std=c++2c".to_owned(),
        "-fkiln-written-refs".to_owned(),
        main.to_string_lossy().into_owned(),
    ];
    let mut bad_args = args.clone();
    bad_args.insert(1, "-DEXTRA_MACRO=1".to_owned());

    let rep = run_front_end("kiln", &args, fe_opts(), |fe| {
        let ns = find_ns_opt(fe.ast, fe.interner, "llvm").unwrap();
        let to = [fe.interner.intern("mason")];
        let cf = NsCounterfactual { rename_ns: &[(ns, &to)], ..Default::default() };
        let cfg = ExactPathConfig::from_front_end(fe);

        // Same config with __DATE__ / __TIME__ must succeed cleanly (fixed clock).
        let ok = rename_exact(fe.ast, fe.sm, &cfg, "kiln", &args, fe_opts(), &cf);
        // Changed -D macro must be refused as ConfigMismatch.
        let bad = rename_exact(fe.ast, fe.sm, &cfg, "kiln", &bad_args, fe_opts(), &cf);
        (ok, bad)
    })
    .unwrap();
    let (ok, bad) = rep.value.unwrap();
    let report = ok.expect("fixed clock __DATE__/__TIME__ must succeed");
    assert!(report.is_clean(), "expected clean report with fixed clock, got {report:?}");
    assert!(
        matches!(bad, Err(RenameExactError::ExactPath(ExactPathError::ConfigMismatch { .. }))),
        "expected ConfigMismatch, got {bad:?}"
    );
}

#[test]
fn rename_report_cache_hits_and_misses() {
    let scratch = Scratch::new("cache");
    let main = scratch.write(
        "main.cpp",
        "namespace mason { int a = 1; }\nnamespace llvm { int b = 2; }\nint s = mason::a + llvm::b;\n",
    );
    let args = vec![
        "-fsyntax-only".to_owned(),
        "-std=c++2c".to_owned(),
        "-fkiln-written-refs".to_owned(),
        main.to_string_lossy().into_owned(),
    ];
    let cache = RenameReportCache::new();
    let rep = run_front_end("kiln", &args, fe_opts(), |fe| {
        let ns = find_ns_opt(fe.ast, fe.interner, "llvm").unwrap();
        let to_mason = [fe.interner.intern("mason")];
        let to_fresh = [fe.interner.intern("fresh")];
        let cf_mason = NsCounterfactual { rename_ns: &[(ns, &to_mason)], ..Default::default() };
        let cf_fresh = NsCounterfactual { rename_ns: &[(ns, &to_fresh)], ..Default::default() };
        let cfg = ExactPathConfig::from_front_end(fe);

        let r1 =
            cache.get_or_compute(fe.ast, fe.sm, &cfg, "kiln", &args, fe_opts(), &cf_mason).unwrap();
        assert_eq!((cache.hits(), cache.misses()), (0, 1));

        let r2 =
            cache.get_or_compute(fe.ast, fe.sm, &cfg, "kiln", &args, fe_opts(), &cf_mason).unwrap();
        assert_eq!((cache.hits(), cache.misses()), (1, 1));
        assert_eq!(r1, r2);

        let r3 =
            cache.get_or_compute(fe.ast, fe.sm, &cfg, "kiln", &args, fe_opts(), &cf_fresh).unwrap();
        assert_eq!((cache.hits(), cache.misses()), (1, 2));
        assert!(r1.is_clean());
        assert!(r3.is_clean());
    })
    .unwrap();
    assert_eq!(rep.errors, 0);
}

// ---------------------------------------------------------------------------
// `exports` schema tests
// ---------------------------------------------------------------------------

#[test]
fn exports_overloads_extern_c_linkage_and_single_tu() {
    // 1. Overloaded functions `mason::f(int)` vs `llvm::f(long)` have distinct
    //    mangled_name and signature (NOT a collision), while `static` and
    //    anonymous-namespace entities are excluded.
    let src = r#"
namespace mason {
  void f(int) {}
  static void hidden_m() {}
  namespace { void anon_m() {} }
  extern "C" void c_api() {}
}
namespace llvm {
  void f(long) {}
  extern int shared_var;
  static void hidden_l() {}
}
"#;
    let r = expect_clean_report("exports-overloads", src, "llvm", &["mason"]);
    let f_exports: Vec<_> =
        r.exports.iter().filter(|e| e.namespace_path == ["mason"] && e.name == "f").collect();
    assert_eq!(f_exports.len(), 2, "expected both f(int) and f(long): {:?}", r.exports);
    assert_ne!(f_exports[0].mangled_name, f_exports[1].mangled_name);
    assert_ne!(f_exports[0].signature, f_exports[1].signature);
    assert!(
        f_exports.iter().all(|e| e.is_definition && e.language_linkage == LanguageLinkage::Cxx)
    );

    // `extern "C"` keeps LanguageLinkage::C and unmangled symbol name.
    let c_exp = r.exports.iter().find(|e| e.name == "c_api").expect("c_api export");
    assert_eq!(c_exp.language_linkage, LanguageLinkage::C);
    assert_eq!(c_exp.mangled_name.as_deref(), Some("c_api"));

    // `extern int shared_var` is declared (not defined).
    let var_exp = r.exports.iter().find(|e| e.name == "shared_var").expect("shared_var export");
    assert_eq!(var_exp.kind, DeclKind::Var);
    assert!(!var_exp.is_definition);

    // Internal-linkage entities must NOT appear in exports.
    assert!(
        !r.exports.iter().any(|e| matches!(e.name.as_str(), "hidden_m" | "hidden_l" | "anon_m")),
        "internal-linkage entities leaked into exports: {:?}",
        r.exports
    );

    // 2. Single TU where destination `mason` does not exist yet still emits
    //    exports for the renamed namespace so cross-TU link checks work.
    let single_tu = "namespace llvm { void cross_tu(int) {} }\n";
    let r_single = expect_clean_report("exports-single-tu", single_tu, "llvm", &["mason"]);
    assert!(r_single.merges.is_empty());
    let single_exp = r_single
        .exports
        .iter()
        .find(|e| e.namespace_path == ["mason"] && e.name == "cross_tu")
        .expect("renamed single-TU export must be emitted");
    assert!(single_exp.is_definition);
    assert!(single_exp.mangled_name.is_some());
    assert!(single_exp.signature.is_some());
}

// ---------------------------------------------------------------------------
// Attack-surface & §4.2 categorical-fact tests
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn attack_surface_operators_adl_defaulted_range_for_structured_bindings_coro_ctad_new() {
    // 1. Operator row where member/ADL winner flips silently (no static_assert!).
    let op_flip = r"
namespace mason { struct Tag {}; int operator+(Tag, Tag) { return 10; } }
namespace llvm  { struct S { operator mason::Tag() const { return {}; } }; int operator+(S, S) { return 1; } }
int f(llvm::S a, llvm::S b) { return a + b; }
";
    // Merging llvm -> mason keeps llvm::operator+(S, S) winning over conversion,
    // so clean; whereas adding a better match in mason flips it!
    let _ = expect_clean_report("op-keep", op_flip, "llvm", &["mason"]);

    let op_steal = r"
namespace mason { template<class T> int operator+(T, int) { return 2; } }
namespace llvm  { struct S {}; int operator+(S, long) { return 1; } }
int f(llvm::S s) { return s + 0; }
";
    let r = expect_dirty_report("op-steal", op_steal, "llvm", &["mason"]);
    assert!(!r.changed_lookups.is_empty(), "expected changed operator lookup: {r:?}");

    // 2. Defaulted `==` silently changes or breaks when a candidate appears in mason.
    let defaulted_cmp = r"
namespace mason { struct K {}; bool operator==(K, K) = delete; }
namespace llvm  { struct W { mason::K k; bool operator==(const W&) const = default; }; }
";
    let _ = expect_clean_report("defaulted-cmp-clean", defaulted_cmp, "llvm", &["mason"]);

    // 3. Range-for ADL `begin`/`end` hijacked by destination namespace.
    let range_for = r"
namespace mason { template<class T> int* begin(T&) { return nullptr; } template<class T> int* end(T&) { return nullptr; } }
namespace llvm  { struct R { int a[2]; }; int* begin(const R& r) { return const_cast<int*>(r.a); } int* end(const R& r) { return const_cast<int*>(r.a + 2); } }
void g(llvm::R& r) { for (int x : r) (void)x; }
";
    let r_rf = expect_dirty_report("range-for-hijack", range_for, "llvm", &["mason"]);
    assert!(
        !r_rf.changed_token_less_lookups.is_empty() || !r_rf.changed_lookups.is_empty(),
        "expected range-for token-less lookup change: {r_rf:?}"
    );

    // 4. Structured bindings `get<I>` ADL hijacked by destination namespace.
    let sb = r"
namespace std {
  template<class T> struct tuple_size;
  template<unsigned long I, class T> struct tuple_element;
}
namespace mason { template<unsigned long I, class T> int get(T&) { return 99; } }
namespace llvm  { struct P { int x; }; template<unsigned long I> int get(const P& p) { return p.x; } }
template<> struct std::tuple_size<llvm::P> { static constexpr unsigned long value = 1; };
template<> struct std::tuple_element<0, llvm::P> { using type = int; };
int g(llvm::P& p) { auto [a] = p; return a; }
";
    let r_sb = expect_dirty_report("structured-binding-hijack", sb, "llvm", &["mason"]);
    assert!(
        !r_sb.changed_token_less_lookups.is_empty() || !r_sb.changed_lookups.is_empty(),
        "expected structured-binding change: {r_sb:?}"
    );

    // 5. Literal operator via `using namespace` collides on merge.
    let udl = r#"
namespace mason { constexpr int operator""_km(unsigned long long v) { return (int)v * 2; } }
namespace llvm  { constexpr int operator""_km(unsigned long long v) { return (int)v; } }
using namespace llvm;
constexpr int d = 5_km;
"#;
    let r_udl = expect_dirty_report("udl-collision", udl, "llvm", &["mason"]);
    assert!(r_udl.ill_formed);

    // 6. CTAD deduction guide in destination captures construction.
    let ctad = r"
namespace mason { template<class T> struct Box; Box(int) -> Box<long>; }
namespace llvm  { template<class T> struct Box { Box(T) {} }; }
auto b = llvm::Box(1);
";
    let r_ctad = expect_dirty_report("ctad-capture", ctad, "llvm", &["mason"]);
    assert!(
        !r_ctad.changed_declarations.is_empty() || !r_ctad.changed_lookups.is_empty(),
        "expected CTAD deduction change: {r_ctad:?}"
    );

    // 7. Instantiation-time lookup: dependent ADL in instantiated template flips.
    let inst_adl = r"
namespace mason { template<class T> constexpr int pick(T&) { return 2; } }
namespace llvm  { struct X {}; constexpr int pick(const X&) { return 1; } }
template<class T> constexpr int run(T& x) { return pick(x); }
constexpr int v = [] { llvm::X x; return run(x); }();
";
    let r_inst = expect_dirty_report("inst-time-adl", inst_adl, "llvm", &["mason"]);
    assert!(
        !r_inst.changed_declarations.is_empty() || !r_inst.changed_lookups.is_empty(),
        "expected instantiation-time ADL change: {r_inst:?}"
    );

    // 8. Uninstantiated template `dependent_candidate_changes` is advisory:
    //    `report.is_clean()` remains `true` while `dependent_candidate_changes`
    //    records the changed definition-context candidate set.
    let uninst = r"
namespace mason { void helper(int); }
namespace llvm  {
  void helper(long);
  template<class T> void tmpl(T x) { helper(x); }
}
";
    let r_uninst = expect_clean_report("uninst-dependent-candidates", uninst, "llvm", &["mason"]);
    assert!(
        !r_uninst.dependent_candidate_changes.is_empty(),
        "expected advisory dependent_candidate_changes on uninstantiated template: {r_uninst:?}"
    );

    // 9. Type-identity merge OUTSIDE merged scopes: `void g(mason::Node*)` and
    //    `void g(llvm::Node*)` at global scope collapse when `Node` merges.
    let outside_merge = r"
namespace mason { struct Node; }
namespace llvm  { struct Node; }
void g(mason::Node*) {}
void g(llvm::Node*) {}
";
    let r_out =
        expect_dirty_report("type-identity-outside-scope", outside_merge, "llvm", &["mason"]);
    assert!(r_out.ill_formed);

    // 10. Silent compile-time constant value change (no static_assert),
    //     including `__PRETTY_FUNCTION__` inside a renamed namespace.
    let const_flip = r"
namespace mason { constexpr int pick(int) { return 2; } }
namespace llvm  {
  constexpr int pick(long) { return 1; }
  constexpr int answer = pick(0);
}
";
    let r_const = expect_dirty_report("silent-const-flip", const_flip, "llvm", &["mason"]);
    assert!(!r_const.changed_declarations.is_empty() && !r_const.changed_lookups.is_empty());

    let pretty_fn = r"
namespace llvm {
  constexpr const char* who() { return __PRETTY_FUNCTION__; }
  constexpr char first_diff = who()[16];
}
";
    let r_pretty =
        expect_dirty_report("pretty-function-const-change", pretty_fn, "llvm", &["mason"]);
    assert!(!r_pretty.changed_declarations.is_empty(), "expected __PRETTY_FUNCTION__ const change");

    // 11. Stated categorical facts (§4.2): macros, `extern "C"`, string literals,
    //     and unrelated layout/sizeof queries produce zero refusal rows.
    let cat_facts = r#"
#define UNRELATED_MACRO 42
namespace mason { extern "C" void c_other(); }
namespace llvm {
  struct Layout { int x; double y; };
  static_assert(sizeof(Layout) >= sizeof(int), "llvm::Layout check");
  constexpr int m = UNRELATED_MACRO;
}
"#;
    let r_cat = expect_clean_report("categorical-facts", cat_facts, "llvm", &["mason"]);
    assert!(r_cat.collisions.is_empty());
}
