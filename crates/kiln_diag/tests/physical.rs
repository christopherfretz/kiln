//! Typed physical locations on diagnostics and notes (`spec/diag.md` §10.5, WP-5218).

mod common;

use common::{arg, assert_text, at, mac, offset, source, sp, sub, text};
use kiln_diag::{
    Diag, DiagEngine, DiagId, DiagOptions, MacroChain, MemorySink, Physical, PhysicalLoc,
    SCRATCH_BUFFER_NAME, diag_records, physical_loc,
};
use kiln_source::hash::content_hash;
use kiln_source::{ExpansionKind, LazyFile, Loc, SourceManager, Span, WorkDir};

#[test]
fn line_directives_keep_distinct_physical_offsets_and_real_path() {
    let src = "\
#line 77 \"same.cpp\"
int first_error_here = bad1;
#line 77 \"same.cpp\"
int second_error_here = bad2;
";
    let (sm, f) = source("real_input.cpp", src);
    // Register the two `#line 77 "same.cpp"` directives at the lines right after each directive.
    sm.add_line_directive(f, offset(&sm, f, 2, 1), 77, Some("same.cpp"));
    sm.add_line_directive(f, offset(&sm, f, 4, 1), 77, Some("same.cpp"));

    let off1 = offset(&sm, f, 2, 24);
    let off2 = offset(&sm, f, 4, 25);
    assert_ne!(off1, off2);

    let opts = DiagOptions::default();
    let mem = MemorySink::new();
    let e = DiagEngine::new(&sm, &opts, mem.clone());
    Diag::new(DiagId::pp_endif_without_if, sp(&sm, f, 2, 24, 4))
        .note(DiagId::note_previous_definition, sp(&sm, f, 4, 25, 4))
        .emit(&e);
    Diag::new(DiagId::pp_endif_without_if, sp(&sm, f, 4, 25, 4)).emit(&e);

    let raw = mem.take();
    assert_eq!(raw.len(), 2);
    assert_eq!(
        raw[0].physical,
        Physical::Known {
            loc: PhysicalLoc { file: f, path: "real_input.cpp".into(), offset: off1 },
            macro_chain: None,
        }
    );
    assert_eq!(
        raw[0].notes[0].physical,
        Physical::Known {
            loc: PhysicalLoc { file: f, path: "real_input.cpp".into(), offset: off2 },
            macro_chain: None,
        }
    );
    assert_eq!(
        raw[1].physical,
        Physical::Known {
            loc: PhysicalLoc { file: f, path: "real_input.cpp".into(), offset: off2 },
            macro_chain: None,
        }
    );

    // DiagRecord preserves presumed location and carries physical location on both head and notes.
    let recs = diag_records(&sm, &opts, &raw);
    assert_eq!(recs.len(), 2);
    assert_eq!(recs[0].location.as_ref().unwrap().presumed_file, "same.cpp");
    assert_eq!(recs[0].location.as_ref().unwrap().line, 77);
    assert_eq!(recs[1].location.as_ref().unwrap().presumed_file, "same.cpp");
    assert_eq!(recs[1].location.as_ref().unwrap().line, 77);
    assert_eq!(recs[0].physical, raw[0].physical);
    assert_eq!(recs[0].notes[0].physical, raw[0].notes[0].physical);
    assert_eq!(recs[1].physical, raw[1].physical);

    // Text output remains byte-identical (presumed locations).
    let rendered = text(&sm, &["-fno-caret-diagnostics"], |e| {
        Diag::new(DiagId::pp_endif_without_if, sp(&sm, f, 2, 24, 4)).emit(e);
        Diag::new(DiagId::pp_endif_without_if, sp(&sm, f, 4, 25, 4)).emit(e);
    });
    assert_text(
        &rendered,
        "same.cpp:77:24: error: #endif without #if\n\
         same.cpp:77:25: error: #endif without #if\n\
         2 errors generated.\n",
    );
}

#[test]
fn nested_macro_chain_is_outermost_last() {
    let src = "\
#define M2 nope
#define M1 M2
int x = M1;
";
    let (sm, f) = source("nested.cpp", src);
    let m1_use = sp(&sm, f, 3, 9, 2);
    let m2_in_m1 = at(&sm, f, 2, 12);
    let nope_in_m2 = at(&sm, f, 1, 12);

    let e_m1 = mac(&sm, m2_in_m1, 2, m1_use, m1_use);
    let e_m2 = mac(&sm, nope_in_m2, 4, sub(e_m1, 0, 2), sub(e_m1, 0, 2));

    let p = physical_loc(&sm, e_m2);
    assert_eq!(
        p,
        Physical::Known {
            loc: PhysicalLoc { file: f, path: "nested.cpp".into(), offset: offset(&sm, f, 3, 9) },
            macro_chain: Some(MacroChain {
                spelling: Some(PhysicalLoc {
                    file: f,
                    path: "nested.cpp".into(),
                    offset: offset(&sm, f, 1, 12),
                }),
                expansions: vec![
                    PhysicalLoc {
                        file: f,
                        path: "nested.cpp".into(),
                        offset: offset(&sm, f, 2, 12),
                    },
                    PhysicalLoc {
                        file: f,
                        path: "nested.cpp".into(),
                        offset: offset(&sm, f, 3, 9),
                    },
                ],
            }),
        }
    );
    assert_eq!(p.macro_chain().unwrap().outermost().unwrap().offset, offset(&sm, f, 3, 9));
}

#[test]
fn macro_arg_wrapping_macro_collects_inner_then_outer_expansions() {
    let src = "\
#define M2 nope
#define M1 M2
#define WRAP(x) (x)
int v = WRAP(M1);
";
    let (sm, f) = source("arg_nested.cpp", src);
    let m1_arg_use = sp(&sm, f, 4, 14, 2);
    let wrap_use = sp(&sm, f, 4, 9, 8);
    let wrap_name = sp(&sm, f, 4, 9, 4);

    let e_m1 = mac(&sm, at(&sm, f, 2, 12), 2, m1_arg_use, m1_arg_use);
    let e_m2 = mac(&sm, at(&sm, f, 1, 12), 4, sub(e_m1, 0, 2), sub(e_m1, 0, 2));
    let e_wrap = mac(&sm, at(&sm, f, 3, 17), 3, wrap_use, wrap_name);
    let e_arg = arg(&sm, e_m2, 4, sub(e_wrap, 1, 2));

    let p = physical_loc(&sm, e_arg);
    let Physical::Known { loc, macro_chain: Some(chain) } = p else {
        panic!("expected Known with MacroChain, got {p:?}");
    };
    // Caret (`getFileLoc`) lands on M1 inside WRAP(M1).
    assert_eq!(loc.offset, offset(&sm, f, 4, 14));
    assert_eq!(chain.spelling.as_ref().unwrap().offset, offset(&sm, f, 1, 12));
    let offs: Vec<u32> = chain.expansions.iter().map(|e| e.offset).collect();
    assert_eq!(
        offs,
        vec![
            offset(&sm, f, 2, 12), // M2 in #define M1
            offset(&sm, f, 4, 14), // M1 in WRAP(M1)
            offset(&sm, f, 3, 18), // x in #define WRAP(x) (x)
            offset(&sm, f, 4, 9),  // WRAP in int v = WRAP(M1) (outermost last)
        ]
    );
}

#[test]
fn builtin_nolocation_and_cross_file_scratch_ambiguous() {
    let sm = SourceManager::new();
    let builtin = sm.add_virtual("<built-in>", "#define F(1) 2\n".into()).unwrap();
    let cmdline = sm.add_virtual("<command line>", "#define X 1\n".into()).unwrap();
    let scratch = sm.add_virtual(SCRATCH_BUFFER_NAME, "pasted\n".into()).unwrap();
    let file_a = sm.add_virtual("a.cpp", "int a;\n".into()).unwrap();
    let file_b = sm.add_virtual("b.cpp", "int b;\n".into()).unwrap();

    // Direct builtin and scratch buffers -> Builtin.
    assert_eq!(physical_loc(&sm, sm.loc(builtin, 10)), Physical::Builtin);
    assert_eq!(physical_loc(&sm, sm.loc(cmdline, 8)), Physical::Builtin);
    assert_eq!(physical_loc(&sm, sm.loc(scratch, 0)), Physical::Builtin);

    // Invalid and unknown locations -> NoLocation.
    assert_eq!(physical_loc(&sm, Loc::INVALID), Physical::NoLocation);
    assert_eq!(physical_loc(&sm, Loc::from_raw(0x7fff_fffe)), Physical::NoLocation);

    // Builtin macro expanded in a real file -> Known with spelling: None and expansion in real file.
    let exp_in_a = sp(&sm, file_a, 1, 5, 1);
    let from_builtin = mac(&sm, sm.loc(builtin, 10), 1, exp_in_a, exp_in_a);
    assert_eq!(
        physical_loc(&sm, from_builtin),
        Physical::Known {
            loc: PhysicalLoc { file: file_a, path: "a.cpp".into(), offset: 4 },
            macro_chain: Some(MacroChain {
                spelling: None,
                expansions: vec![PhysicalLoc { file: file_a, path: "a.cpp".into(), offset: 4 }],
            }),
        }
    );

    // Scratch-spelled expansion spanning two distinct physical files -> Ambiguous.
    let cross_span = Span::new(sm.loc(file_a, 4), sm.loc(file_b, 4));
    let cross_paste = sm
        .add_expansion(
            sm.loc(scratch, 0),
            6,
            cross_span,
            ExpansionKind::Macro { name: sp(&sm, file_a, 1, 5, 1) },
        )
        .unwrap();
    assert_eq!(
        physical_loc(&sm, cross_paste),
        Physical::Ambiguous {
            candidates: vec![
                PhysicalLoc { file: file_a, path: "a.cpp".into(), offset: 4 },
                PhysicalLoc { file: file_b, path: "b.cpp".into(), offset: 4 },
            ],
        }
    );
}

#[test]
fn lazy_buffer_available_vs_unavailable() {
    let dir = std::env::temp_dir().join(format!("kiln-diag-phys-lazy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let ok_path = dir.join("ok.h");
    let ok_text = "int ok_decl;\n";
    std::fs::write(&ok_path, ok_text).unwrap();

    let stale_path = dir.join("stale.h");
    let stale_copy_path = dir.join("stale_copy.h");
    let old_text = "int old_decl;\n";
    let new_text = "int new_decl;\n";
    std::fs::write(&stale_path, new_text).unwrap();
    std::fs::write(&stale_copy_path, new_text).unwrap();

    let sm = SourceManager::new();
    sm.set_work_dir(WorkDir::at(&dir).unwrap());
    let LazyFile::Added(f_ok) = sm.add_lazy_file(
        "ok.h",
        &ok_path,
        ok_text.len() as u32,
        content_hash(ok_text.as_bytes()),
        None,
    ) else {
        panic!("expected Added for ok.h");
    };
    let LazyFile::Added(f_stale) = sm.add_lazy_file(
        "stale.h",
        &stale_path,
        old_text.len() as u32,
        content_hash(old_text.as_bytes()),
        None,
    ) else {
        panic!("expected Added for stale.h");
    };
    let LazyFile::Added(f_stale_copy) = sm.add_lazy_file(
        "stale_copy.h",
        &stale_copy_path,
        old_text.len() as u32,
        content_hash(old_text.as_bytes()),
        Some(Box::new(move || Some(old_text.to_owned()))),
    ) else {
        panic!("expected Added for stale_copy.h");
    };
    let f_recorded = sm.add_recorded_copy("recorded.cppm", old_text.to_owned()).unwrap();

    assert_eq!(
        physical_loc(&sm, sm.loc(f_ok, 4)),
        Physical::Known {
            loc: PhysicalLoc { file: f_ok, path: "ok.h".into(), offset: 4 },
            macro_chain: None,
        }
    );
    assert_eq!(physical_loc(&sm, sm.loc(f_stale, 4)), Physical::NoLocation);
    assert_eq!(physical_loc(&sm, sm.loc(f_stale_copy, 4)), Physical::NoLocation);
    assert_eq!(physical_loc(&sm, sm.loc(f_recorded, 4)), Physical::NoLocation);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn forwarded_macro_arg_has_no_duplicate_outermost_site() {
    let src = "\
#define ID(x) x
#define TWICE(x) ID(x)
int a1 = TWICE(bad_twice);
";
    let (sm, f) = source("fwd.cpp", src);
    let twice_use = sp(&sm, f, 3, 10, 16);
    let twice_name = sp(&sm, f, 3, 10, 5);
    let e_twice = mac(&sm, at(&sm, f, 2, 18), 5, twice_use, twice_name);
    let e_arg_twice = arg(&sm, at(&sm, f, 3, 16), 9, sub(e_twice, 3, 4));
    let e_id = mac(&sm, at(&sm, f, 1, 15), 1, sub(e_twice, 0, 5), sub(e_twice, 0, 2));
    let e_arg_id = arg(&sm, e_arg_twice, 9, sub(e_id, 0, 1));

    let p = physical_loc(&sm, e_arg_id);
    let Physical::Known { loc, macro_chain: Some(chain) } = p else {
        panic!("expected Known with MacroChain, got {p:?}");
    };
    assert_eq!(loc.offset, offset(&sm, f, 3, 16));
    assert_eq!(chain.spelling.as_ref().unwrap().offset, offset(&sm, f, 3, 16));
    let offs: Vec<u32> = chain.expansions.iter().map(|e| e.offset).collect();
    assert_eq!(
        offs,
        vec![
            offset(&sm, f, 1, 15), // x in #define ID(x) x
            offset(&sm, f, 2, 18), // ID in #define TWICE(x) ID(x)
            offset(&sm, f, 3, 10), // TWICE in int a1 = TWICE(bad_twice); (outermost last)
        ]
    );
}

#[test]
fn intermediate_macro_inside_forwarded_arg_is_preserved_up_to_join() {
    let src = "\
#define ID(x) x
#define NEG(y) -y
#define WNEG(x) ID(NEG(x))
int a4 = WNEG(bad_wneg);
";
    let (sm, f) = source("wneg.cpp", src);
    // WNEG(bad_wneg): body is `ID(NEG(x))` (len 10) at line 3 col 17.
    let wneg_use = sp(&sm, f, 4, 10, 14);
    let wneg_name = sp(&sm, f, 4, 10, 4);
    let outer_exp = mac(&sm, at(&sm, f, 3, 17), 10, wneg_use, wneg_name);
    // `x` is at offset 7..8 inside `ID(NEG(x))`.
    let outer_arg = arg(&sm, at(&sm, f, 4, 15), 8, sub(outer_exp, 7, 8));
    // `NEG(x)` is at offset 3..9 inside `ID(NEG(x))`; body is `-y` (len 2) at line 2 col 16.
    let mid_exp = mac(&sm, at(&sm, f, 2, 16), 2, sub(outer_exp, 3, 9), sub(outer_exp, 3, 6));
    let mid_arg = arg(&sm, outer_arg, 8, sub(mid_exp, 1, 2));
    // `ID(NEG(x))` is at offset 0..10 inside `ID(NEG(x))`; body is `x` (len 1) at line 1 col 15.
    let inner_exp = mac(&sm, at(&sm, f, 1, 15), 1, sub(outer_exp, 0, 10), sub(outer_exp, 0, 2));
    let inner_arg = arg(&sm, mid_arg, 8, sub(inner_exp, 0, 1));

    let p = physical_loc(&sm, inner_arg);
    let Physical::Known { loc, macro_chain: Some(chain) } = p else {
        panic!("expected Known with MacroChain, got {p:?}");
    };
    assert_eq!(loc.offset, offset(&sm, f, 4, 15));
    assert_eq!(chain.spelling.as_ref().unwrap().offset, offset(&sm, f, 4, 15));
    let offs: Vec<u32> = chain.expansions.iter().map(|e| e.offset).collect();
    assert_eq!(
        offs,
        vec![
            offset(&sm, f, 2, 17), // y in #define NEG(y) -y
            offset(&sm, f, 3, 20), // NEG in #define WNEG(x) ID(NEG(x))
            offset(&sm, f, 1, 15), // x in #define ID(x) x
            offset(&sm, f, 3, 17), // ID in #define WNEG(x) ID(NEG(x))
            offset(&sm, f, 4, 10), // WNEG in int a4 = WNEG(bad_wneg); (outermost last)
        ]
    );
}
