//! Adversarial regression suite for exact-path `DeclMap` owner coherence
//! (HIGH-1), deny-by-default moved-declaration semantic compatibility (MED-1),
//! input drift refusal (MED-2), and positive valid-move preservation
//! (WP-3994, PR #1076 r4).
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::DeclId;
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, ExactPathError, FileEdit, MovedDecl, TextReplacement,
    UnmappedReason, run_exact_path,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const COPIES: &str = "struct Y { char c[1]; }; struct Z { char c[2]; };
template<bool B> struct V {};
template<class O> struct M {
  template<class T> using A = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
};
template<class T> using AY = typename M<Y>::template A<T>;
template<class T> using AZ = typename M<Z>::template A<T>;";

const CONCEPTS: &str =
    "template<class T> concept C1 = true;\ntemplate<class T> concept C2 = sizeof(T) > 0;";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let sanitized: String =
            name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let dir = std::env::temp_dir()
            .join(format!("kiln-exact-attack-{sanitized}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn opts() -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o.record_lookups = true;
    o
}

fn text_of(ast: &Ast, sm: &kiln_source::SourceManager, d: DeclId) -> Option<String> {
    let fr = ast.decl_extents.decl_file_range(d, sm).ok()?;
    fr.text(sm).map(str::to_owned)
}

fn decl_ident(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

fn outermost_at(ast: &Ast, sm: &kiln_source::SourceManager, s: u32, e: u32) -> Option<DeclId> {
    let mut c: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| {
            ast.decl_extents.decl_file_range(d, sm).is_ok_and(|fr| fr.start == s && fr.end == e)
        })
        .collect();
    c.sort_by_key(|&d| {
        let pri = match ast.decls.get(d).kind() {
            DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate => 0u8,
            _ => 1u8,
        };
        (pri, d)
    });
    c.first().copied()
}

struct CaseOutcome {
    moved_results: Vec<(DeclKind, Option<DeclId>, Option<UnmappedReason>)>,
    interior_mapped_count: usize,
    swapped_member_mapped: Vec<(String, String)>,
    mismatched_texts: Vec<(DeclKind, String, String)>,
}

/// Lays out `origs` in `namespace A { ... }`, deletes them, pastes `pasted`
/// into `namespace {dst} { ... }`, and applies explicit `MovedDecl` pairs
/// `(orig_idx, pasted_idx)`. Verifies `DeclMap::verify_invariants` and zero
/// parse errors on both `P` and `P'`.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn run_case(
    label: &str,
    std_flag: &str,
    prelude: &str,
    origs: &[&str],
    pasted: &[&str],
    dst: &str,
    mapping: &[(usize, usize)],
    check_member_name: Option<&str>,
) -> CaseOutcome {
    let dir = Scratch::new(label);
    let body = origs.join(" ");
    let code = format!("{prelude}\nnamespace A {{ {body} }}\nnamespace {dst} {{\n}}\n");
    let main = dir.0.join("t.cpp");
    std::fs::write(&main, &code).unwrap();

    let a_open = code.rfind("namespace A { ").unwrap() + "namespace A { ".len();
    let mut orig_ranges: Vec<(u32, u32)> = Vec::new();
    let mut off = a_open;
    for o in origs {
        orig_ranges.push((u32::try_from(off).unwrap(), u32::try_from(off + o.len()).unwrap()));
        off += o.len() + 1;
    }

    let dst_hdr = format!("namespace {dst} {{\n");
    let paste_at = u32::try_from(code.rfind(&dst_hdr).unwrap() + dst_hdr.len() - 1).unwrap();
    let del_total: u32 = origs.iter().map(|o| u32::try_from(o.len()).unwrap()).sum();
    let ins = format!("\n{}\n", pasted.join("\n"));
    let base = paste_at - del_total;
    let mut pasted_ranges: Vec<(u32, u32)> = Vec::new();
    let mut p = base + 1;
    for t in pasted {
        let len = u32::try_from(t.len()).unwrap();
        pasted_ranges.push((p, p + len));
        p += len + 1;
    }

    let cl: Vec<String> = ["-fsyntax-only", std_flag, main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let mut outcome: Option<CaseOutcome> = None;
    let r = run_front_end("kiln++", &cl, opts(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);

        let mut reps: Vec<TextReplacement> =
            orig_ranges.iter().map(|&(s, e)| TextReplacement::delete(s, e)).collect();
        reps.push(TextReplacement::insert(paste_at, ins.clone()));

        let mut moves = Vec::new();
        let mut moved_ids = Vec::new();
        for &(i, j) in mapping {
            let (s, e) = orig_ranges[i];
            let d = outermost_at(p_ast, p_sm, s, e)
                .unwrap_or_else(|| panic!("[{label}] no decl at orig {i}: '{}'", origs[i]));
            moved_ids.push(d);
            moves.push(MovedDecl {
                decl: d,
                target_file: main.clone(),
                target_start: pasted_ranges[j].0,
                target_end: pasted_ranges[j].1,
            });
        }

        let edit = ExactPathEdit {
            file_edits: vec![FileEdit { path: main.clone(), replacements: reps }],
            moves,
            paste_floor: None,
        };

        let out = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts(), &edit, |u| {
            let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
            u.decl_map.verify_invariants(p_ast, n_ast).expect("DeclMap invariants");

            let moved_results = moved_ids
                .iter()
                .map(|&d| {
                    (p_ast.decls.get(d).kind(), u.decl_map.get(d), u.decl_map.unmapped_reason(d))
                })
                .collect();

            // Count any declaration strictly inside any orig range (excluding the
            // explicit moved roots themselves) that mapped.
            let mut interior_mapped_count = 0usize;
            for d in p_ast.decls.ids() {
                if moved_ids.contains(&d) {
                    continue;
                }
                if let Ok(fr) = p_ast.decl_extents.decl_file_range(d, p_sm)
                    && orig_ranges.iter().any(|&(s, e)| s <= fr.start && fr.end <= e)
                    && u.decl_map.get(d).is_some()
                {
                    interior_mapped_count += 1;
                }
                // Also catch implicit UsingShadows introduced by any moved Using decl.
                if let Some(using_d) = p_ast.shadow_using(d)
                    && moved_ids.contains(&using_d)
                    && u.decl_map.get(d).is_some()
                {
                    interior_mapped_count += 1;
                }
            }

            let mut swapped_member_mapped = Vec::new();
            if let Some(mname) = check_member_name {
                for d in p_ast.decls.ids() {
                    if decl_ident(p_ast, d) == mname
                        && let Some(dp) = u.decl_map.get(d)
                    {
                        swapped_member_mapped.push((
                            text_of(p_ast, p_sm, d).unwrap_or_default(),
                            text_of(n_ast, n_sm, dp).unwrap_or_default(),
                        ));
                    }
                }
            }

            let mut mismatched_texts = Vec::new();
            for d in p_ast.decls.ids() {
                let k = p_ast.decls.get(d).kind();
                if matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit) {
                    continue;
                }
                let Some(dp) = u.decl_map.get(d) else { continue };
                if let (Some(a), Some(b)) = (text_of(p_ast, p_sm, d), text_of(n_ast, n_sm, dp))
                    && a != b
                {
                    mismatched_texts.push((k, a, b));
                }
            }

            CaseOutcome {
                moved_results,
                interior_mapped_count,
                swapped_member_mapped,
                mismatched_texts,
            }
        })
        .unwrap_or_else(|e| panic!("[{label}] run_exact_path failed: {e}"));

        assert_eq!(out.report.errors, 0, "[{label}] P' errors: {:?}", out.report.first_error);
        outcome = out.report.value;
    })
    .unwrap();
    assert_eq!(r.errors, 0, "[{label}] P errors: {:?}", r.first_error);
    outcome.expect("closure must have produced CaseOutcome")
}

/// Asserts every moved root is rejected with `NoCounterpart` AND ZERO interior
/// declarations (patterns, template params, function params, shadows) mapped.
fn assert_all_rejected(
    label: &str,
    prelude: &str,
    origs: &[&str],
    pasted: &[&str],
    dst: &str,
    mapping: &[(usize, usize)],
) {
    let res = run_case(label, "-std=c++20", prelude, origs, pasted, dst, mapping, None);
    for (i, (kind, mapped, reason)) in res.moved_results.iter().enumerate() {
        assert!(
            mapped.is_none(),
            "[{label}] moved root #{i} ({kind:?}) must NOT cross-map (got {mapped:?})"
        );
        assert_eq!(
            *reason,
            Some(UnmappedReason::SignatureChanged),
            "[{label}] moved root #{i} ({kind:?}) expected SignatureChanged, got {reason:?}"
        );
    }
    assert_eq!(
        res.interior_mapped_count, 0,
        "[{label}] HIGH-1: ZERO interior declarations of rejected moved blocks may map (found {}, mismatched={:?})",
        res.interior_mapped_count, res.mismatched_texts
    );
    assert!(
        res.mismatched_texts.is_empty(),
        "[{label}] unexpected text mismatches in mapped declarations: {:?}",
        res.mismatched_texts
    );
}

// ---------------------------------------------------------------------------
// 1. HIGH-1 & MED-1: Every must-reject swap / rebind attack case
// ---------------------------------------------------------------------------

#[test]
fn attack_med1_constraints_and_template_heads_reject_swaps() {
    let sw = &[(0, 0), (1, 1)];

    assert_all_rejected(
        "requires-clause",
        CONCEPTS,
        &[
            "template<class T> requires C1<T> void f(T){}",
            "template<class T> requires C2<T> void f(T){}",
        ],
        &[
            "template<class T> requires C2<T> void f(T){}",
            "template<class T> requires C1<T> void f(T){}",
        ],
        "B",
        sw,
    );

    assert_all_rejected(
        "type-constraint",
        CONCEPTS,
        &["template<C1 T> void g(T){}", "template<C2 T> void g(T){}"],
        &["template<C2 T> void g(T){}", "template<C1 T> void g(T){}"],
        "B",
        sw,
    );

    assert_all_rejected(
        "trailing-requires",
        CONCEPTS,
        &[
            "template<class T> void h(T) requires C1<T> {}",
            "template<class T> void h(T) requires C2<T> {}",
        ],
        &[
            "template<class T> void h(T) requires C2<T> {}",
            "template<class T> void h(T) requires C1<T> {}",
        ],
        "B",
        sw,
    );

    // Two copies of one requires-expression with other levels (WP-5676).
    assert_all_rejected(
        "requires-expression-levels",
        COPIES,
        &["template<class T> void r(AY<T>*){}", "template<class T> void r(AZ<T>*){}"],
        &["template<class T> void r(AZ<T>*){}", "template<class T> void r(AY<T>*){}"],
        "B",
        sw,
    );

    assert_all_rejected(
        "constrained-auto-nttp",
        CONCEPTS,
        &["template<C1 auto N> void na(){}", "template<C2 auto N> void na(){}"],
        &["template<C2 auto N> void na(){}", "template<C1 auto N> void na(){}"],
        "B",
        sw,
    );

    // Exact HIGH-1 repro: same byte length, NTTP int vs long. Neither template
    // NOR its pattern Function NOR `class T` NOR `N` may cross-map!
    assert_all_rejected(
        "nttp-type-head-high1",
        "",
        &["template<class T, int  N> void th(T){}", "template<class T, long N> void th(T){}"],
        &["template<class T, long N> void th(T){}", "template<class T, int  N> void th(T){}"],
        "B",
        sw,
    );

    assert_all_rejected(
        "ttp-head",
        "",
        &[
            "template<template<class> class    TT> void tt(TT<int>){}",
            "template<template<class...> class TT> void tt(TT<int>){}",
        ],
        &[
            "template<template<class...> class TT> void tt(TT<int>){}",
            "template<template<class> class    TT> void tt(TT<int>){}",
        ],
        "B",
        sw,
    );
}

#[test]
fn attack_med1_types_usings_specializations_and_rebind_reject_swaps() {
    let sw = &[(0, 0), (1, 1)];

    assert_all_rejected(
        "qualified-param-types",
        "namespace X { struct T {}; } namespace Y { struct T {}; }",
        &["void q(X::T){}", "void q(Y::T){}"],
        &["void q(Y::T){}", "void q(X::T){}"],
        "B",
        sw,
    );

    // Verbatim move whose meaning silently changes (`A::Tag` -> `B::Tag`) MUST
    // be rejected even though the source text bytes are identical.
    assert_all_rejected(
        "verbatim-move-changing-meaning",
        "namespace A { struct Tag {}; } namespace B { struct Tag {}; }",
        &["void vm(Tag){}"],
        &["void vm(Tag){}"],
        "B",
        &[(0, 0)],
    );

    assert_all_rejected(
        "unnamed-types",
        "struct { int a; } ua; struct { int a; } ub;",
        &["void w(decltype(ua)){}", "void w(decltype(ub)){}"],
        &["void w(decltype(ub)){}", "void w(decltype(ua)){}"],
        "B",
        sw,
    );

    assert_all_rejected(
        "using-declarations",
        "namespace X { void u(int); } namespace Y { void u(long); }",
        &["using X::u;", "using Y::u;"],
        &["using Y::u;", "using X::u;"],
        "B",
        sw,
    );

    assert_all_rejected(
        "partial-specializations",
        "namespace A { template<class T> struct S {}; }",
        &["template<class T> struct S<T*> {};", "template<class T> struct S<T&> {};"],
        &["template<class T> struct S<T&> {};", "template<class T> struct S<T*> {};"],
        "A",
        sw,
    );

    assert_all_rejected(
        "explicit-specializations",
        "namespace A { template<class T> struct E {}; }",
        &["template<> struct E<int > {};", "template<> struct E<long> {};"],
        &["template<> struct E<long> {};", "template<> struct E<int > {};"],
        "A",
        sw,
    );
}

#[test]
fn attack_med1_swapped_members_inside_moved_classes_and_templates() {
    // Ref-qualifier members swapped inside a moved class: `M` maps, swapped `m`
    // methods must NOT cross-map.
    let ref_res = run_case(
        "ref-qual-members-swapped",
        "-std=c++20",
        "",
        &["struct M { void m() &  {} void m() && {} };"],
        &["struct M { void m() && {} void m() &  {} };"],
        "B",
        &[(0, 0)],
        Some("m"),
    );
    assert!(ref_res.moved_results[0].1.is_some(), "struct M should map");
    assert!(
        ref_res.swapped_member_mapped.is_empty(),
        "swapped ref-qualified methods must NOT cross-map: {:?}",
        ref_res.swapped_member_mapped
    );

    // CV-qualifier members swapped inside a moved class: `K` maps, swapped `m`
    // methods must NOT cross-map.
    let cv_res = run_case(
        "cv-qual-members-swapped",
        "-std=c++20",
        "",
        &["struct K { void m() const    {} void m() volatile {} };"],
        &["struct K { void m() volatile {} void m() const    {} };"],
        "B",
        &[(0, 0)],
        Some("m"),
    );
    assert!(cv_res.moved_results[0].1.is_some(), "struct K should map");
    assert!(
        cv_res.swapped_member_mapped.is_empty(),
        "swapped cv-qualified methods must NOT cross-map: {:?}",
        cv_res.swapped_member_mapped
    );

    // Constrained members swapped inside a moved class template: `Q` maps,
    // swapped `m` methods must NOT cross-map.
    let con_res = run_case(
        "constrained-members-swapped",
        "-std=c++20",
        CONCEPTS,
        &["template<class T> struct Q { void m() requires C1<T> {} void m() requires C2<T> {} };"],
        &["template<class T> struct Q { void m() requires C2<T> {} void m() requires C1<T> {} };"],
        "B",
        &[(0, 0)],
        Some("m"),
    );
    assert!(con_res.moved_results[0].1.is_some(), "template<class T> struct Q should map");
    assert!(
        con_res.swapped_member_mapped.is_empty(),
        "swapped constrained methods must NOT cross-map: {:?}",
        con_res.swapped_member_mapped
    );
}

#[test]
fn attack_med1_valid_moves_redeclarations_and_collision_eviction() {
    // Requalify Tag -> A::Tag: valid semantic-preserving move -> MUST map!
    let rq = run_case(
        "requalify-tag-to-a-tag",
        "-std=c++20",
        "namespace A { struct Tag {}; } namespace B { struct Tag {}; }",
        &["void rq(Tag){}"],
        &["void rq(A::Tag){}"],
        "B",
        &[(0, 0)],
        None,
    );
    assert!(rq.moved_results[0].1.is_some(), "valid requalified move rq(A::Tag) must map");

    // Default argument edit: same canonical function signature `void(int)` ->
    // `da` maps cleanly (default argument is not part of function type).
    let da = run_case(
        "default-arg-edit",
        "-std=c++20",
        "",
        &["void da(int = 1){}"],
        &["void da(int = 2){}"],
        "B",
        &[(0, 0)],
        None,
    );
    assert!(da.moved_results[0].1.is_some(), "da(int) with edited default arg should map");

    // Identical redeclarations moved to distinct targets: both map cleanly 1-to-1.
    let r = run_case(
        "identical-redecls",
        "-std=c++20",
        "",
        &["void r(int);", "void r(int);"],
        &["void r(int);", "void r(int);"],
        "B",
        &[(0, 0), (1, 1)],
        None,
    );
    assert!(r.moved_results[0].1.is_some() && r.moved_results[1].1.is_some());
    assert_ne!(r.moved_results[0].1, r.moved_results[1].1, "must map 1-to-1");

    // Two moves claiming the exact same target -> BOTH evicted as Ambiguous,
    // and ZERO interior parameters cross-map!
    let col = run_case(
        "two-moves-to-one-target",
        "-std=c++20",
        "",
        &["void r2(int);", "void r2(int);"],
        &["void r2(int);", "void r2(int);"],
        "B",
        &[(0, 0), (1, 0)],
        None,
    );
    assert_eq!(col.moved_results[0].1, None);
    assert_eq!(col.moved_results[1].1, None);
    assert_eq!(col.moved_results[0].2, Some(UnmappedReason::Ambiguous));
    assert_eq!(col.moved_results[1].2, Some(UnmappedReason::Ambiguous));
    assert_eq!(col.interior_mapped_count, 0, "no interior ParmVar may map after collision");
}

// ---------------------------------------------------------------------------
// 2. Positive valid-move preservation under deny-by-default
// ---------------------------------------------------------------------------

#[test]
fn positive_valid_moves_map_cleanly_under_deny_by_default() {
    let cases: &[(&str, &str, &str, &str)] = &[
        ("valid-requires-clause", CONCEPTS, "template<class T> requires C1<T> void f(T){}", "B"),
        ("valid-type-constraint", CONCEPTS, "template<C1 T> void g(T){}", "B"),
        ("valid-trailing-requires", CONCEPTS, "template<class T> void h(T) requires C1<T> {}", "B"),
        ("valid-requires-expression-levels", COPIES, "template<class T> void r(AY<T>*){}", "B"),
        ("valid-constrained-auto-nttp", CONCEPTS, "template<C1 auto N> void na(){}", "B"),
        ("valid-ttp", "", "template<template<class> class TT> void tt(TT<int>){}", "B"),
        ("valid-unnamed-type-param", "struct { int a; } ua;", "void w(decltype(ua)){}", "B"),
        ("valid-using-decl", "namespace X { void u(int); }", "using X::u;", "B"),
        (
            "valid-partial-spec",
            "namespace A { template<class T> struct S {}; }",
            "template<class T> struct S<T*> {};",
            "A",
        ),
        (
            "valid-explicit-spec",
            "namespace A { template<class T> struct E {}; }",
            "template<> struct E<int> {};",
            "A",
        ),
        (
            "valid-class-ref-cv-members",
            "",
            "struct M { void m() & {} void m() && {} void c() const {} };",
            "B",
        ),
        (
            "valid-class-template-constrained-members",
            CONCEPTS,
            "template<class T> struct Q { void m() requires C1<T> {} void n() requires C2<T> {} };",
            "B",
        ),
    ];

    for &(label, prelude, decl_src, dst) in cases {
        let res =
            run_case(label, "-std=c++20", prelude, &[decl_src], &[decl_src], dst, &[(0, 0)], None);
        assert!(
            res.moved_results[0].1.is_some(),
            "[{label}] valid move of '{decl_src}' must map, got unmapped={:?}",
            res.moved_results[0].2
        );
        assert!(
            res.mismatched_texts.is_empty(),
            "[{label}] valid move produced unexpected text mismatch: {:?}",
            res.mismatched_texts
        );
    }
}

// ---------------------------------------------------------------------------
// 3. MED-2: Input drift refusal (unedited header, base overlay, edited file, BMI)
// ---------------------------------------------------------------------------

fn assert_header_drift_refused(label: &str, via_overlay: bool) {
    let dir = Scratch::new(label);
    let hdr = dir.0.join("h.h");
    std::fs::write(&hdr, "namespace N { void f(char); }\n").unwrap();
    let main = dir.0.join("m.cpp");
    let code = "#include \"h.h\"\nnamespace A { int x; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let mut o = opts();
        if via_overlay {
            let mut ov = kiln_source::Overlay::new();
            ov.replace(&hdr, Arc::from(&b"namespace N { void f(long); }\n"[..])).unwrap();
            o.overlay = Some(Arc::new(ov));
        } else {
            std::fs::write(&hdr, "namespace N { void f(long); }\n").unwrap();
        }
        let at = u32::try_from(code.find("namespace B {}").unwrap()).unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(at, "// c\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, o, &edit, |_| ())
            .expect_err("header drift MUST be refused with ExactPathError::InputDrift");
        assert!(
            matches!(err, ExactPathError::InputDrift { .. }),
            "[{label}] expected InputDrift, got {err:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0, "[{label}] P errors: {:?}", r.first_error);
}

#[test]
fn attack_med2_unedited_header_drift_refused() {
    assert_header_drift_refused("header-changed-on-disk", false);
    assert_header_drift_refused("header-replaced-by-base-overlay", true);
}

#[test]
fn attack_med2_edited_file_base_overlay_drift_refused() {
    let dir = Scratch::new("edited-file-overlay-drift");
    let main = dir.0.join("m.cpp");
    let code = "namespace A { int x = 1; }\nnamespace B {}\n";
    std::fs::write(&main, code).unwrap();
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let r = run_front_end("kiln++", &cl, opts(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);

        // Caller supplies a base overlay that modifies the edited file away from P.
        let mut ov = kiln_source::Overlay::new();
        ov.replace(&main, Arc::from(&b"namespace A { long x = 999; }\nnamespace B {}\n"[..]))
            .unwrap();
        let mut o = opts();
        o.overlay = Some(Arc::new(ov));

        let at = u32::try_from(code.find("namespace B {}").unwrap()).unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main.clone(),
                replacements: vec![TextReplacement::insert(at, "// edit\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, o, &edit, |_| ())
            .expect_err("edited-file base-overlay drift MUST be refused");
        assert!(
            matches!(err, ExactPathError::InputDrift { .. }),
            "expected InputDrift, got {err:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0, "P errors: {:?}", r.first_error);
}

#[test]
fn attack_med2_bmi_content_drift_refused() {
    let dir = Scratch::new("bmi-content-drift");
    let mod_src = dir.0.join("drift_mod.cppm");
    let pcm_path = dir.0.join("drift_mod.pcm");
    let main_path = dir.0.join("main.cpp");

    let kiln_bin = env!("CARGO_BIN_EXE_kiln");

    // 1. Build v1 of the BMI at `drift_mod.pcm`.
    std::fs::write(&mod_src, "export module DriftMod;\nexport int mf(int x) { return x; }\n")
        .unwrap();
    let out1 = Command::new(kiln_bin)
        .args([
            "-std=c++20",
            "--precompile",
            mod_src.to_str().unwrap(),
            "-o",
            pcm_path.to_str().unwrap(),
        ])
        .output()
        .expect("invoke kiln --precompile v1");
    assert!(
        out1.status.success(),
        "precompile v1 failed: {}",
        String::from_utf8_lossy(&out1.stderr)
    );

    let main_code = "import DriftMod;\nnamespace A { int a = 1; }\nnamespace B {}\n";
    std::fs::write(&main_path, main_code).unwrap();
    let cl: Vec<String> = [
        "-fsyntax-only",
        "-std=c++20",
        &format!("-fmodule-file=DriftMod={}", pcm_path.display()),
        main_path.to_str().unwrap(),
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();

    let r = run_front_end("kiln++", &cl, opts(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);

        // 2. Overwrite the SAME `drift_mod.pcm` path with v2 (different BMI contents).
        std::fs::write(&mod_src, "export module DriftMod;\nexport long mf(long x) { return x; }\n")
            .unwrap();
        let out2 = Command::new(kiln_bin)
            .args([
                "-std=c++20",
                "--precompile",
                mod_src.to_str().unwrap(),
                "-o",
                pcm_path.to_str().unwrap(),
            ])
            .output()
            .expect("invoke kiln --precompile v2");
        assert!(
            out2.status.success(),
            "precompile v2 failed: {}",
            String::from_utf8_lossy(&out2.stderr)
        );

        let at = u32::try_from(main_code.find("namespace B {}").unwrap()).unwrap();
        let edit = ExactPathEdit {
            file_edits: vec![FileEdit {
                path: main_path.clone(),
                replacements: vec![TextReplacement::insert(at, "// edit\n")],
            }],
            moves: vec![],
            paste_floor: None,
        };
        let err = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts(), &edit, |_| ())
            .expect_err("BMI content drift at same path MUST be refused");
        assert!(
            matches!(err, ExactPathError::InputDrift { .. }),
            "expected InputDrift for drifted BMI, got {err:?}"
        );
    })
    .unwrap();
    assert_eq!(r.errors, 0, "P errors: {:?}", r.first_error);
}
