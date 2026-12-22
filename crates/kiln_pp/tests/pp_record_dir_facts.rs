//! Recorded directive, module-directive, `_Pragma`, restored-prefix, and
//! client-discard facts in [`PpRecord`] (WP-5533, spec/pp.md "Fates").

use std::collections::BTreeSet;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::{
    DirFact, DirLineKind, MemoryResolver, ModDirFact, ModuleOptions, PpOptions, PpRecord,
    PpRecordScope, PragmaDisposition, PragmaOpFact, Preprocessor, RecordCarry, RecordFlags,
};
use kiln_snap::{Reader, Writer};
use kiln_source::{FileId, Loc, SourceManager};

struct RunOut {
    sm: SourceManager,
    interner: Interner,
    main: FileId,
    rec: PpRecord,
    tokens: Vec<(TokKind, Loc)>,
    diag_count: u32,
}

fn run_with(
    src: &str,
    headers: &[(&str, &str)],
    mut configure: impl FnMut(&mut PpOptions),
) -> RunOut {
    let sm = SourceManager::new();
    let interner = Interner::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.pp_record = true;
    configure(&mut opts);
    let mut resolver = MemoryResolver::new();
    for &(name, body) in headers {
        if std::path::Path::new(name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
        {
            resolver = resolver.with_resource(name, body.as_bytes());
        } else {
            resolver = resolver.with_header(name, body);
        }
    }
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(resolver));
    pp.enter_main_file(main);
    let mut tokens = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        tokens.push((t.kind, t.span.lo));
    }
    let rec = *pp.take_record().expect("recording is on");
    let diag_count = engine.error_count();
    drop(pp);
    drop(engine);
    RunOut { sm, interner, main, rec, tokens, diag_count }
}

fn main_dir_facts(out: &RunOut) -> Vec<(u32, DirFact)> {
    out.rec
        .dir_facts()
        .filter_map(|f| {
            let (file, _) = out.sm.offset_of(f.hash)?;
            (file == out.main).then(|| (out.sm.line_col(f.hash).unwrap().line, f))
        })
        .collect()
}

fn all_dir_facts_by_file(out: &RunOut) -> Vec<(String, u32, DirFact)> {
    out.rec
        .dir_facts()
        .filter_map(|f| {
            let (file, _) = out.sm.offset_of(f.hash)?;
            let line = out.sm.line_col(f.hash)?.line;
            Some((out.sm.file_name(file).to_owned(), line, f))
        })
        .collect()
}

#[test]
fn all_24_directive_kinds_pinned() {
    let src = "\
#
# 2 \"t.cpp\"
#define X 1
#ifdef X
#elifdef X
#elifndef Y
#else
#endif
#ifndef Z
#elif 0
#endif
#if 0
#elif 1
#endif
#undef X
#include \"inc.h\"
#import \"imp.h\"
const char eb[] = {
#embed \"data.bin\"
};
#line 40 \"t.cpp\"
#warning \"w\"
#error \"e\"
#pragma once
#ident \"id\"
#sccs \"sc\"
#bogus_directive
";
    let headers = [
        ("inc.h", "#include_next \"inc2.h\"\n"),
        ("inc2.h", "int inc2;\n"),
        ("imp.h", "int imp;\n"),
        ("data.bin", "A"),
        ("im.h", "#define FROM_IM 7\nint im_discarded;\n"),
    ];
    let out = run_with(src, &headers, |opts| {
        opts.predefines = "# 1 \"<command line>\" 1\n#__include_macros \"im.h\"\n##\n".to_owned();
    });
    let all = all_dir_facts_by_file(&out);
    let kinds: BTreeSet<DirLineKind> = all.iter().map(|(_, _, f)| f.kind).collect();
    let expected = [
        DirLineKind::Null,
        DirLineKind::LineMarker,
        DirLineKind::If,
        DirLineKind::Ifdef,
        DirLineKind::Ifndef,
        DirLineKind::Elif,
        DirLineKind::Elifdef,
        DirLineKind::Elifndef,
        DirLineKind::Else,
        DirLineKind::Endif,
        DirLineKind::Include,
        DirLineKind::IncludeNext,
        DirLineKind::Import,
        DirLineKind::Embed,
        DirLineKind::Define,
        DirLineKind::Undef,
        DirLineKind::Line,
        DirLineKind::Error,
        DirLineKind::Warning,
        DirLineKind::Pragma,
        DirLineKind::Ident,
        DirLineKind::Sccs,
        DirLineKind::IncludeMacros,
        DirLineKind::Invalid,
    ];
    for k in expected {
        assert!(kinds.contains(&k), "missing directive kind {k:?}; got {kinds:?}");
    }
    assert_eq!(kinds.len(), 24);
    assert!(out.rec.dir_facts().all(|f| f.hash.is_file() && f.hash <= f.end));
    assert!(out.rec.dump_dir_facts(&out.sm, &out.interner).contains("include_macros"));
}

#[test]
fn skipped_groups_and_macro_hash_emit_no_dir_facts() {
    let src = "\
#if 0
#define DEAD 1
#undef DEAD
#include \"missing.h\"
#pragma once
#if 1
#else
#endif
#bogus
#elif 0
#define ALSO_DEAD 2
#else
#define LIVE 3
#endif
#define HASH #
#define EMIT(x) x
EMIT(#)
int ok = LIVE;
";
    let out = run_with(src, &[], |_| {});
    let rows = main_dir_facts(&out);
    let summary: Vec<(u32, DirLineKind)> = rows.iter().map(|(l, f)| (*l, f.kind)).collect();
    assert_eq!(
        summary,
        vec![
            (1, DirLineKind::If),
            (10, DirLineKind::Elif),
            (12, DirLineKind::Else),
            (13, DirLineKind::Define),
            (14, DirLineKind::Endif),
            (15, DirLineKind::Define),
            (16, DirLineKind::Define),
        ],
        "dead skipped-group directives and macro `#` must emit zero dir_facts"
    );
    // Verify active `#elif` / `#else` / `#endif` recorded their OWN `#` location.
    for &(line, f) in &rows {
        let (file, off) = out.sm.offset_of(f.hash).unwrap();
        assert_eq!(file, out.main);
        assert_eq!(out.sm.text(file).as_bytes()[off as usize], b'#', "line {line}");
        assert_eq!(out.sm.line_col(f.end).unwrap().line, line);
    }
}

#[test]
fn unused_text_flag_all_sites_and_clean_twins() {
    let src = "\
#define X 1
#ifdef X extra
int a;
#endif extra
#if 0
#else extra
int b;
#endif /* clean comment */
#ifndef Y extra
#endif
#if 0
#elifdef X extra
#endif
#if 0
#elifndef Y extra
#endif
#undef X extra
#include \"h.h\" extra
#line 10 \"t.cpp\" extra
#pragma once extra
#pragma push_macro(\"Z\") extra
#pragma pop_macro(\"Z\") extra
#pragma push_macro(\"Z\") /* clean */
#pragma pop_macro(\"Z\") /* clean */
#pragma clang diagnostic push extra
#pragma clang diagnostic push
#pragma GCC diagnostic ignored \"-Wundef\" extra
#pragma GCC diagnostic ignored \"-Wundef\"
#pragma clang diagnostic pop
#pragma clang deprecated(Z)
#pragma clang final(Z)
#pragma clang restrict_expansion(Z)
#if 1, 2
#endif
_Pragma(\"push_macro(\\\"Z\\\") extra\")
_Pragma(\"pop_macro(\\\"Z\\\")\")
_Pragma(\"clang deprecated(Z)\")
";
    let headers = [("h.h", "#pragma once /* clean */\n#pragma GCC system_header extra\nint h;\n")];
    let out = run_with(src, &headers, |_| {});
    let by_line: std::collections::BTreeMap<u32, DirFact> =
        main_dir_facts(&out).into_iter().collect();

    // check_eod sites:
    for line in [2, 4, 6, 9, 12, 15, 17, 18, 19] {
        assert!(
            by_line[&line].unused_text,
            "expected unused_text on line {line}: {:?}",
            by_line[&line]
        );
    }
    // pragma_eod, push/pop trailing, diagnostic trailing, macro annotations, #if trailing:
    for line in [20, 21, 22, 25, 27, 30, 31, 32, 33] {
        assert!(
            by_line[&line].unused_text,
            "expected unused_text on line {line}: {:?}",
            by_line[&line]
        );
    }
    // Macro annotations must also be Executed:
    for line in [30, 31, 32] {
        assert_eq!(by_line[&line].pragma, PragmaDisposition::Executed, "line {line}");
    }
    // Clean twins must have unused_text == false:
    for line in [1, 5, 8, 10, 11, 13, 14, 16, 23, 24, 26, 28, 29, 34] {
        assert!(
            !by_line[&line].unused_text,
            "unexpected unused_text on line {line}: {:?}",
            by_line[&line]
        );
    }

    // Header: line 1 clean `#pragma once`, line 2 `#pragma GCC system_header extra`.
    let hdr_rows: Vec<(u32, DirFact)> = all_dir_facts_by_file(&out)
        .into_iter()
        .filter(|(f, _, _)| f == "h.h")
        .map(|(_, l, df)| (l, df))
        .collect();
    assert_eq!(hdr_rows.len(), 2);
    assert_eq!(hdr_rows[0].1.pragma, PragmaDisposition::Executed);
    assert!(!hdr_rows[0].1.unused_text);
    assert_eq!(hdr_rows[1].1.pragma, PragmaDisposition::Executed);
    assert!(hdr_rows[1].1.unused_text);

    // `_Pragma` operator facts:
    let ops: Vec<PragmaOpFact> = out.rec.pragma_op_facts().collect();
    assert_eq!(ops.len(), 3);
    assert_eq!((ops[0].pragma, ops[0].unused_text), (PragmaDisposition::Executed, true));
    assert_eq!((ops[1].pragma, ops[1].unused_text), (PragmaDisposition::Executed, false));
    assert_eq!((ops[2].pragma, ops[2].unused_text), (PragmaDisposition::Executed, true));
}

#[test]
fn pragma_dispositions_hash_and_operator_both_modes() {
    let src = "\
#define PR(s) _Pragma(s)
#define M 1
#pragma once
#pragma push_macro(\"M\")
#pragma pop_macro(\"M\")
#pragma message(\"hi\")
#pragma GCC poison POIS
#pragma GCC diagnostic push
#pragma clang diagnostic ignored \"-Wundef\"
#pragma GCC diagnostic pop
#pragma GCC warning \"gw\"
#pragma GCC error \"ge\"
#pragma clang deprecated(M)
#pragma mark foo
#pragma region r
#pragma endregion
#pragma GCC dependency \"h.h\"
#pragma clang dependency \"h.h\"
#pragma pack(push, 1)
#pragma pack(pop)
#pragma omp parallel
#pragma STDC FENV_ACCESS OFF
#pragma some_unknown_tool arg
PR(\"push_macro(\\\"M\\\")\")
PR(\"pop_macro(\\\"M\\\")\")
PR(\"GCC diagnostic push\")
PR(\"GCC diagnostic pop\")
PR(\"mark foo\")
PR(\"GCC dependency \\\"h.h\\\"\")
PR(\"pack(push, 1)\")
PR(\"pack(pop)\")
PR(\"some_unknown_tool arg\")
";
    let headers = [("h.h", "#pragma GCC system_header\n")];
    for parser_pragmas in [false, true] {
        let out = run_with(src, &headers, |opts| opts.parser_pragmas = parser_pragmas);
        let pragmas: Vec<(u32, PragmaDisposition, bool)> = main_dir_facts(&out)
            .into_iter()
            .filter(|(_, f)| f.kind == DirLineKind::Pragma)
            .map(|(l, f)| (l, f.pragma, f.unused_text))
            .collect();
        assert_eq!(
            pragmas,
            vec![
                (3, PragmaDisposition::Executed, false),
                (4, PragmaDisposition::Executed, false),
                (5, PragmaDisposition::Executed, false),
                (6, PragmaDisposition::Executed, false),
                (7, PragmaDisposition::Executed, false),
                (8, PragmaDisposition::Executed, false),
                (9, PragmaDisposition::Executed, false),
                (10, PragmaDisposition::Executed, false),
                (11, PragmaDisposition::Executed, false),
                (12, PragmaDisposition::Executed, false),
                (13, PragmaDisposition::Executed, true),
                (14, PragmaDisposition::Discarded, false),
                (15, PragmaDisposition::Discarded, false),
                (16, PragmaDisposition::Discarded, false),
                (17, PragmaDisposition::Discarded, false),
                (18, PragmaDisposition::Discarded, false),
                (19, PragmaDisposition::PassedOn, false),
                (20, PragmaDisposition::PassedOn, false),
                (21, PragmaDisposition::PassedOn, false),
                (22, PragmaDisposition::PassedOn, false),
                (23, PragmaDisposition::PassedOn, false),
            ],
            "parser_pragmas={parser_pragmas}"
        );
        let ops: Vec<(PragmaDisposition, bool)> =
            out.rec.pragma_op_facts().map(|p| (p.pragma, p.unused_text)).collect();
        assert_eq!(
            ops,
            vec![
                (PragmaDisposition::Executed, false),
                (PragmaDisposition::Executed, false),
                (PragmaDisposition::Executed, false),
                (PragmaDisposition::Executed, false),
                (PragmaDisposition::Discarded, false),
                (PragmaDisposition::Discarded, false),
                (PragmaDisposition::PassedOn, false),
                (PragmaDisposition::PassedOn, false),
                (PragmaDisposition::PassedOn, false),
            ],
            "parser_pragmas={parser_pragmas}"
        );
    }
}

#[test]
fn unevaluated_operand_if_elif_and_embed() {
    let src = "\
#define A 1
#if 1 || UNDEF
#endif
#if 0 && UNDEF
#endif
#if defined(A) || B
#endif
#if defined(NOPE) && B
#endif
#if 1 ? 1 : UNDEF
#endif
#if 0 ? UNDEF : 1
#endif
#if (1, 2)
#endif
#if 1 || __has_include(\"missing.h\")
#endif
#if (1 && 0) || (0 && 1)
#endif
#if __has_embed(\"data.bin\" prefix(1,))
#endif
#if __has_embed(\"data.bin\" suffix(,2))
#endif
#if __has_embed(\"data.bin\" if_empty(0))
#endif
#if 0
#elif 1 || UNDEF
#endif
#if 0 || 1
#endif
#if 1 && 1
#endif
#if defined(NOPE) || 1
#endif
#if defined(A) && 1
#endif
#if (1 && 1) && (0 || 1)
#endif
#if __has_embed(\"data.bin\")
#endif
#if __has_embed(\"data.bin\" limit(2))
#endif
const char e1[] = {
#embed \"data.bin\" prefix(1,) suffix(,2)
};
const char e2[] = {
#embed \"data.bin\" if_empty(0)
};
const char e3[] = {
#embed \"empty.bin\" if_empty(0)
};
const char e4[] = {
#embed \"empty.bin\" prefix(1,)
};
const char e5[] = {
#embed \"empty.bin\" suffix(,2)
};
const char e6[] = {
#embed \"data.bin\" limit(0 && 1)
};
";
    let headers = [("data.bin", "XY"), ("empty.bin", "")];
    let out = run_with(src, &headers, |_| {});
    let by_line: std::collections::BTreeMap<u32, DirFact> =
        main_dir_facts(&out).into_iter().collect();

    // Unevaluated `#if` / `#elif` lines:
    for line in [2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 22, 24, 27] {
        assert!(
            by_line[&line].unevaluated_operand,
            "expected unevaluated_operand on line {line}: {:?}",
            by_line[&line]
        );
    }
    // Fully evaluated `#if` lines:
    for line in [29, 31, 33, 35, 37, 39, 41] {
        assert!(
            !by_line[&line].unevaluated_operand,
            "unexpected unevaluated_operand on line {line}: {:?}",
            by_line[&line]
        );
    }
    // `#embed` lines:
    assert!(!by_line[&44].unevaluated_operand, "non-empty with prefix+suffix used");
    assert!(by_line[&47].unevaluated_operand, "non-empty with unused if_empty");
    assert!(!by_line[&50].unevaluated_operand, "empty with if_empty used");
    assert!(by_line[&53].unevaluated_operand, "empty with unused prefix");
    assert!(by_line[&56].unevaluated_operand, "empty with unused suffix");
    assert!(by_line[&59].unevaluated_operand, "limit(0 && 1) short-circuit");
}

#[test]
fn module_directives_parse_vs_preprocess_and_attrs() {
    let src = "\
module;
#define ATTR 1
export module m [[ATTR]];
import \"h.h\" [[ATTR]];
import \"h.h\"; int after_semi;
";
    let headers = [("h.h", "#define FROM_H 1\nint h;\n")];

    // Full parse mode (`ModuleOptions { text: false, .. }`): every module/import
    // directive is consumed by `module_directive` and recorded in `mod_dirs`
    // (NOT in `dirs`); `int after_semi;` remains top-level delivered text.
    let parse_out = run_with(src, &headers, |opts| {
        opts.modules = Some(ModuleOptions { text: false, ..ModuleOptions::default() });
    });
    let dirs_in_main: Vec<DirLineKind> =
        main_dir_facts(&parse_out).iter().map(|(_, f)| f.kind).collect();
    assert_eq!(dirs_in_main, vec![DirLineKind::Define]);

    let mods: Vec<(u32, &str, bool)> = parse_out
        .rec
        .mod_dirs()
        .map(|m: ModDirFact| {
            let (f, lo) = parse_out.sm.offset_of(m.lo).unwrap();
            let (_, hi) = parse_out.sm.offset_of(m.end).unwrap();
            let line = parse_out.sm.line_col(m.lo).unwrap().line;
            (line, &parse_out.sm.text(f)[lo as usize..hi as usize], m.has_skipped_attrs)
        })
        .collect();
    assert_eq!(
        mods,
        vec![
            (1, "module;", false),
            (3, "export module m [[ATTR]];", true),
            (4, "import \"h.h\" [[ATTR]];", true),
            (5, "import \"h.h\";", false),
        ]
    );
    // `int after_semi;` on line 5 is delivered to the client!
    assert!(parse_out.tokens.iter().any(|(k, _)| matches!(k, TokKind::Identifier(s) if parse_out.interner.as_str(*s) == "after_semi")));

    // Preprocess-only mode (`ModuleOptions { text: true, .. }`): `module;` and
    // `export module m [[ATTR]];` stay text in `runs`, while header-unit
    // `import "h.h"` is still performed and recorded in `mod_dirs`.
    let pp_out = run_with(src, &headers, |opts| {
        opts.modules = Some(ModuleOptions { text: true, ..ModuleOptions::default() });
    });
    let pp_mods: Vec<(u32, &str, bool)> = pp_out
        .rec
        .mod_dirs()
        .map(|m| {
            let (f, lo) = pp_out.sm.offset_of(m.lo).unwrap();
            let (_, hi) = pp_out.sm.offset_of(m.end).unwrap();
            let line = pp_out.sm.line_col(m.lo).unwrap().line;
            (line, &pp_out.sm.text(f)[lo as usize..hi as usize], m.has_skipped_attrs)
        })
        .collect();
    assert_eq!(
        pp_mods,
        vec![(4, "import \"h.h\" [[ATTR]];", true), (5, "import \"h.h\";", false),]
    );

    // Module directive at EOF with no trailing newline still fits in one entry.
    let eof_out = run_with("module;", &[], |opts| {
        opts.modules = Some(ModuleOptions { text: false, ..ModuleOptions::default() });
    });
    let eof_mods: Vec<ModDirFact> = eof_out.rec.mod_dirs().collect();
    assert_eq!(eof_mods.len(), 1);
    assert!(!eof_mods[0].has_skipped_attrs);
    assert_eq!(eof_out.rec.dir_facts().len(), 0);
}

#[test]
fn imacros_and_nested_include() {
    let headers = [
        ("im_outer.h", "#include \"im_inner.h\"\n#define IM_OUT 1\nint discarded_outer;\n"),
        ("im_inner.h", "#define IM_IN 2\nint discarded_inner;\n"),
    ];
    let out = run_with("int ok = IM_OUT + IM_IN;\n", &headers, |opts| {
        opts.predefines =
            "# 1 \"<command line>\" 1\n#__include_macros \"im_outer.h\"\n##\n".to_owned();
    });
    let all = all_dir_facts_by_file(&out);
    assert!(
        all.iter().any(|(f, _, df)| f == "<built-in>" && df.kind == DirLineKind::IncludeMacros),
        "expected IncludeMacros on <built-in>: {all:?}"
    );
    assert!(
        all.iter().any(|(f, _, df)| f == "im_outer.h" && df.kind == DirLineKind::Include),
        "expected nested Include in im_outer.h"
    );
    assert!(
        all.iter().any(|(f, _, df)| f == "im_inner.h" && df.kind == DirLineKind::Define),
        "expected Define in im_inner.h"
    );
    // Neither discarded_outer nor discarded_inner is delivered.
    for name in ["discarded_outer", "discarded_inner"] {
        assert!(
            !out.tokens.iter().any(
                |(k, _)| matches!(k, TokKind::Identifier(s) if out.interner.as_str(*s) == name)
            )
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn client_discarded_structure_scope_invariance_and_snapshot_round_trip() {
    let src = "\
#define A 1
#if defined(A) || B
#pragma once
#pragma mark m
#pragma pack(push, 1)
#pragma pack(pop)
_Pragma(\"push_macro(\\\"A\\\") extra\")
int x = A;
#endif extra
";

    // 1. Structure scope records nothing in the new tables.
    let struct_out = run_with(src, &[], |opts| opts.pp_record_scope = PpRecordScope::Structure);
    assert_eq!(struct_out.rec.dir_facts().len(), 0);
    assert_eq!(struct_out.rec.mod_dirs().len(), 0);
    assert_eq!(struct_out.rec.pragma_op_facts().len(), 0);
    assert_eq!(struct_out.rec.carried_inclusions(), 0);
    assert!(struct_out.rec.dump_dir_facts(&struct_out.sm, &struct_out.interner).is_empty());

    // 2. Recording Full vs Off produces identical tokens, Locs, Symbols, and diagnostics.
    let full_out = run_with(src, &[], |_| {});
    let (off_tokens, off_diags) = {
        let sm = SourceManager::new();
        let interner = Interner::new();
        let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = PpOptions::new(Std::Cxx26);
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(MemoryResolver::new()));
        pp.enter_main_file(main);
        let mut toks = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            toks.push((t.kind, t.span.lo));
        }
        (toks, engine.error_count())
    };
    assert_eq!(full_out.tokens.len(), off_tokens.len());
    assert_eq!(full_out.diag_count, off_diags);
    for ((k1, l1), (k2, l2)) in full_out.tokens.iter().zip(off_tokens.iter()) {
        assert_eq!(l1, l2);
        assert_eq!(std::mem::discriminant(k1), std::mem::discriminant(k2));
    }

    // 3. `client_discarded` and `audit_reads`.
    assert!(!full_out.rec.client_discarded());
    let before_note = full_out.rec.audit_reads();
    full_out.rec.note_client_discarded();
    assert_eq!(full_out.rec.audit_reads(), before_note, "note_client_discarded is not a read");
    assert!(full_out.rec.client_discarded());
    assert_eq!(full_out.rec.audit_reads(), before_note + 1);

    // 4. Snapshot encode/decode round-trip + carried_inclusions (with and without record).
    let sm = SourceManager::new();
    let interner = Interner::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let pch_h = sm
        .add_virtual(
            "pch.h",
            "#include \"sub.h\"\n#define P 1\n#if P || Q\n#pragma mark m\n#endif extra\n"
                .to_owned(),
        )
        .unwrap();
    let resolver = MemoryResolver::new().with_header("sub.h", "int sub;\n");
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.pp_record = true;
    opts.main_is_header = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts.clone());
    pp.set_include_resolver(Box::new(resolver));
    pp.enter_main_file(pch_h);
    while !pp.next().is_eof() {}
    pp.note_client_discarded();
    pp.end_main_file().unwrap();
    let prefix_incs = pp.record().unwrap().incs().len();
    assert_eq!(prefix_incs, 1);

    let mut state_w = Writer::new();
    pp.snap_put(&mut state_w).unwrap();
    let state_bytes = state_w.into_bytes();
    let mut rec_w = Writer::new();
    pp.snap_put_record(&mut rec_w);
    let rec_bytes = rec_w.into_bytes();

    // Restore WITH record: carried_inclusions == prefix_incs, dir_facts and client_discarded preserved.
    let mut pp2 = Preprocessor::new(&sm, &engine, &interner, opts.clone());
    pp2.set_include_resolver(Box::new(MemoryResolver::new()));
    pp2.snap_restore(&mut Reader::new(&state_bytes)).unwrap();
    assert_eq!(
        pp2.snap_restore_record(&mut Reader::new(&rec_bytes)).unwrap(),
        RecordCarry::Restored
    );
    let main2 = sm.add_virtual("main.cpp", "#include \"post.h\"\nint y = P;\n".to_owned()).unwrap();
    let r2 = MemoryResolver::new().with_header("post.h", "int post;\n");
    pp2.set_include_resolver(Box::new(r2));
    pp2.enter_next_main_file(main2).unwrap();
    while !pp2.next().is_eof() {}
    let rec2 = pp2.record().unwrap();
    assert_eq!(rec2.carried_inclusions(), prefix_incs);
    assert_eq!(rec2.incs().len(), prefix_incs + 1);
    assert!(rec2.client_discarded());
    assert!(rec2.dir_facts().any(|f| f.kind == DirLineKind::If && f.unevaluated_operand));
    assert!(
        rec2.dir_facts()
            .any(|f| f.kind == DirLineKind::Pragma && f.pragma == PragmaDisposition::Discarded)
    );
    assert!(rec2.dir_facts().any(|f| f.kind == DirLineKind::Endif && f.unused_text));

    // Restore WITHOUT record: carried_inclusions == 0 and RESTORED gap set.
    let mut pp3 = Preprocessor::new(&sm, &engine, &interner, opts);
    pp3.set_include_resolver(Box::new(MemoryResolver::new()));
    pp3.snap_restore(&mut Reader::new(&state_bytes)).unwrap();
    assert_eq!(pp3.snap_restore_record(&mut Reader::new(&[])).unwrap(), RecordCarry::NotCarried);
    let rec3 = pp3.record().unwrap();
    assert_eq!(rec3.carried_inclusions(), 0);
    assert!(rec3.gaps().contains(RecordFlags::RESTORED));
    assert!(!rec3.client_discarded());
}
