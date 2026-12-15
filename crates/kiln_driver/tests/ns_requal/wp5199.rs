//! WP-5199: unqualified non-member function and function-template expressions
//! (`[basic.lookup.unqual]`, `[namespace.qual]`, `[over.match.best]`,
//! `[temp.deduct.call]/6`, `[over.over]`, `[basic.lookup.argdep]`,
//! `[namespace.udir]`).
//!
//! For an unqualified non-member function or function-template expression on
//! the non-ADL path whose complete recorded routes are all
//! `RouteKind::Ordinary` in namespace or translation-unit scope, requalification
//! reconstructs the full pre-edit unqualified lookup set `before` via
//! `NamespaceLookupAt::lookup` and compares the post-edit lookup set `after`
//! by canonical entity key (across redeclarations and PCH boundaries,
//! preserving `UsingShadow` identity):
//! - When the reference is directly the callee (postfix-expression) of a
//!   non-UDL `CallExpr`, any subset `selected ⊆ after ⊆ before` certifies
//!   (`[over.match.best]`).
//! - For any non-callee use of an overload-set name (argument, initializer,
//!   `&f`, template argument), exact full-set equality `after == before` is
//!   required because dropping an overload can alter template argument
//!   deduction (`[temp.deduct.call]/6`, `[over.over]`).

use std::process::Command;
use std::sync::Arc;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::{
    Io, OpeningWrapSegment, RequalReason, RequalSession, SharedWriter, SplitSide,
    requal_admissible, respell_admissible, respell_admissible_projected,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::target::Target;
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

use super::*;

/// Unqualified call to a moved overload set from a retained class: both `mask`
/// overloads move from `legacy` to `acme` while `Keep` stays in `legacy`.
const OVERLOAD_REPRO_HEADER: &str = "\
#pragma once
namespace legacy {
inline bool mask(unsigned long v) { return v != 0; }
inline bool mask(unsigned long v, unsigned &i) { i = 0; return mask(v); }
struct Keep {
  unsigned long v = 1;
  bool m() const { return mask(v); }
};
}
";

const OVERLOAD_REPRO_MAIN: &str = "\
#include \"repro.h\"
int main() {
  legacy::Keep k{};
  if (!k.m()) return 1;
  unsigned i = 7;
  if (!acme::mask(1ul, i) || i != 0) return 2;
  return 0;
}
";

/// Compiles `path` (plus any extra args) with `clang++-{compat}` and executes
/// the resulting binary when `accept` is true, or verifies compilation fails
/// when `accept` is false.
fn clang_with_args(path: &Path, extra_args: &[&str], compat: u8, accept: bool) {
    let exe = path.with_extension(format!("c{compat}.run"));
    let compiler = format!("clang++-{compat}");
    let mut cmd = Command::new(&compiler);
    cmd.args(["-std=c++20"]).args(extra_args).arg(path).arg("-o").arg(&exe);
    let result = match cmd.output() {
        Ok(result) => result,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("{compiler}: {e}"),
    };
    assert_eq!(
        result.status.success(),
        accept,
        "{compiler} {}: {}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    if accept {
        let status = Command::new(&exe).status().unwrap();
        assert!(status.success(), "{compiler} runtime failed for {}: {status}", path.display());
    }
}

fn clang(path: &Path, compat: u8, accept: bool) {
    clang_with_args(path, &[], compat, accept);
}

fn clang_exit_code(path: &Path, compat: u8) -> Option<i32> {
    let exe = path.with_extension(format!("c{compat}.code.run"));
    let compiler = format!("clang++-{compat}");
    let result =
        match Command::new(&compiler).args(["-std=c++20"]).arg(path).arg("-o").arg(&exe).output() {
            Ok(result) => result,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => panic!("{compiler}: {e}"),
        };
    assert!(
        result.status.success(),
        "{compiler} {}: {}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    Command::new(&exe).status().unwrap().code()
}

fn header_loc(
    fe: &FrontEnd<'_, '_>,
    file_suffix: &str,
    text: &str,
    needle: &str,
) -> kiln_source::Loc {
    let offset = text.find(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    let opening = fe
        .ast
        .namespace_defs()
        .find(|n| {
            fe.sm
                .offset_of(n.namespace_kw)
                .is_some_and(|(file, _)| Path::new(fe.sm.file_name(file)).ends_with(file_suffix))
        })
        .unwrap_or_else(|| panic!("no namespace opening in {file_suffix}"));
    let (_, ns_off) = fe.sm.offset_of(opening.namespace_kw).unwrap();
    let base = kiln_source::Loc::from_raw(opening.namespace_kw.to_raw() - ns_off);
    base.with_offset(u32::try_from(offset).unwrap())
}

fn row_at_loc(fe: &FrontEnd<'_, '_>, loc: kiln_source::Loc, role: RefRole) -> WrittenRefId {
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            (r.role == role && fe.sm.expansion_loc(r.range.lo) == loc).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing {role:?} row at {loc:?}"))
}

fn split_opening_at<'a>(
    fe: &'a FrontEnd<'a, '_>,
    file_suffix: &str,
    text: &str,
    cut_needle: &str,
    new_root: &str,
) -> (RequalSession<'a, 'static>, DeclId) {
    let ast = fe.ast;
    let legacy = ns(ast, &["legacy"]);
    let opening = ast
        .namespace_defs()
        .find(|n| {
            ast.first(n.decl) == legacy
                && fe.sm.offset_of(n.namespace_kw).is_some_and(|(file, _)| {
                    Path::new(fe.sm.file_name(file)).ends_with(file_suffix)
                })
        })
        .unwrap();
    let cut = header_loc(fe, file_suffix, text, cut_needle);
    let segments = [
        OpeningWrapSegment {
            opening: opening.decl,
            start: None,
            end: Some(cut),
            side: SplitSide::Moved,
        },
        OpeningWrapSegment {
            opening: opening.decl,
            start: Some(cut),
            end: None,
            side: SplitSide::Retained,
        },
    ];
    let session = RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[opening.decl],
        &segments,
        ast.symbols().intern(new_root),
        &[],
    )
    .unwrap();
    (session, opening.decl)
}

/// Moved overload set called unqualified from a retained class
/// (`[basic.lookup.unqual]`, `[namespace.qual]`, `[over.match.best]`): both
/// `mask` overloads move to `acme`, `Keep` stays in `legacy`. Both
/// `acme::mask(v)` and `::acme::mask(v)` certify at compat 19 and 22, the
/// internal call `mask(v)` on the moved side keeps its unqualified spelling,
/// unchanged `mask(v)` on the retained side refuses, and both edited programs
/// compile and execute cleanly under `clang++-19` and `clang++-22`.
#[test]
fn moved_overload_set_certifies_and_runs() {
    let main_unsplit = "#include \"repro.h\"\nint main() { return legacy::Keep{}.m() ? 0 : 1; }\n";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        scratch.write("repro.h", OVERLOAD_REPRO_HEADER);
        let path = scratch.write("main.cpp", main_unsplit);
        let (unrooted, rooted) = parse_at_compat(&path, main_unsplit, compat, |fe, _, _| {
            let ast = fe.ast;
            let (session, _) =
                split_opening_at(fe, "repro.h", OVERLOAD_REPRO_HEADER, "struct Keep", "acme");

            // Retained-side call in `Keep::m()`
            let keep_call_loc = header_loc(fe, "repro.h", OVERLOAD_REPRO_HEADER, "mask(v); }\n};");
            let keep_call = row_at_loc(fe, keep_call_loc, RefRole::Expr);
            let acme = session.projected_ref_owner(keep_call).unwrap();
            let tu = NsRef::Real(ast.tu);

            // Unchanged unqualified call on the retained side must refuse.
            assert_eq!(
                respell_admissible(&session, keep_call, 0, tu, false),
                Err(RequalReason::QualifierUnstable),
                "compat {compat}: unqualified mask(v) in retained Keep::m must refuse"
            );

            // Qualifying to `acme::` and `::acme::` certifies across all three APIs.
            let u1 = requal_admissible(&session, keep_call, acme, false).unwrap();
            let u2 = respell_admissible(&session, keep_call, 0, acme, false).unwrap();
            let u3 = respell_admissible_projected(&session, keep_call, 0, false).unwrap();
            assert_eq!(u1, u2);
            assert_eq!(u1, u3);

            let r1 = requal_admissible(&session, keep_call, acme, true).unwrap();
            let r2 = respell_admissible(&session, keep_call, 0, acme, true).unwrap();
            let r3 = respell_admissible_projected(&session, keep_call, 0, true).unwrap();
            assert_eq!(r1, r2);
            assert_eq!(r1, r3);

            // Moved-side recursive-sibling call `mask(v)` inside `mask(unsigned long, unsigned&)`
            // stays unqualified and also certifies now that both sides see the full overload set.
            let moved_call_loc =
                header_loc(fe, "repro.h", OVERLOAD_REPRO_HEADER, "mask(v); }\nstruct Keep");
            let moved_call = row_at_loc(fe, moved_call_loc, RefRole::Expr);
            assert_eq!(respell_admissible(&session, moved_call, 0, tu, false), Ok(Vec::new()));

            (spell(ast, &u1, false), spell(ast, &r1, true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");

        for prefix in [&unrooted, &rooted] {
            let applied = Scratch::new();
            let edited_hdr = OVERLOAD_REPRO_HEADER
                .replace("namespace legacy {", "namespace acme {")
                .replace("struct Keep {", "}\nnamespace legacy {\nstruct Keep {")
                .replace("return mask(v); }\n};", &format!("return {prefix}mask(v); }}\n}};"));
            applied.write("repro.h", &edited_hdr);
            let main_path = applied.write("main.cpp", OVERLOAD_REPRO_MAIN);
            parse_at_compat(&main_path, OVERLOAD_REPRO_MAIN, compat, |_, _, _| {});
            clang(&main_path, compat, true);
        }
    }
}

/// Derived retained class (`struct Keep : Base`): `NamespaceLookupAt::lookup`
/// proves neither `Keep` nor `Base` shadows `mask` or `acme`
/// (`[basic.lookup.unqual]`, `[class.member.lookup]`, `[namespace.qual]`), so
/// both unrooted `acme::mask(v)` and rooted `::acme::mask(v)` certify and run
/// under `clang++-19` and `clang++-22`.
#[test]
fn derived_retained_class_certifies_qualifiers() {
    let header = "\
#pragma once
struct Base { unsigned long v = 1; };
namespace legacy {
inline bool mask(unsigned long v) { return v != 0; }
inline bool mask(unsigned long v, unsigned &i) { i = 0; return mask(v); }
struct Keep : Base {
  bool m() const { return mask(v); }
};
}
";
    let main_unsplit = "#include \"d.h\"\nint main() { return legacy::Keep{}.m() ? 0 : 1; }\n";
    let main_edited = "\
#include \"d.h\"
int main() {
  unsigned i = 1;
  return (legacy::Keep{}.m() && acme::mask(1ul, i) && i == 0) ? 0 : 1;
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        scratch.write("d.h", header);
        let path = scratch.write("main.cpp", main_unsplit);
        let (unrooted, rooted) = parse_at_compat(&path, main_unsplit, compat, |fe, _, _| {
            let ast = fe.ast;
            let (session, _) = split_opening_at(fe, "d.h", header, "struct Keep", "acme");
            let call_loc = header_loc(fe, "d.h", header, "mask(v); }\n};");
            let call = row_at_loc(fe, call_loc, RefRole::Expr);
            let acme = session.projected_ref_owner(call).unwrap();
            let u = requal_admissible(&session, call, acme, false).unwrap();
            let r = requal_admissible(&session, call, acme, true).unwrap();
            (spell(ast, &u, false), spell(ast, &r, true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");

        for prefix in [&unrooted, &rooted] {
            let applied = Scratch::new();
            let edited_hdr = header
                .replace("namespace legacy {", "namespace acme {")
                .replace("struct Keep : Base {", "}\nnamespace legacy {\nstruct Keep : Base {")
                .replace("return mask(v); }\n};", &format!("return {prefix}mask(v); }}\n}};"));
            applied.write("d.h", &edited_hdr);
            let main_path = applied.write("main.cpp", main_edited);
            parse_at_compat(&main_path, main_edited, compat, |_, _, _| {});
            clang(&main_path, compat, true);
        }
    }
}

/// Redeclarations across multiple declarations (forward declaration + inline
/// definition in separate openings, `[basic.lookup.unqual]`, `[namespace.qual]`,
/// `[over.match.best]`) normalize to the same canonical entity set and certify.
#[test]
fn redeclarations_across_openings_normalize_and_certify() {
    let src = "\
namespace legacy {
bool mask(unsigned long v);
bool mask(unsigned long v, unsigned &i);
}
namespace legacy {
inline bool mask(unsigned long v) { return v != 0; }
inline bool mask(unsigned long v, unsigned &i) { i = 0; return mask(v); }
struct Keep {
  unsigned long v = 1;
  bool m() const { return mask(v); }
};
}
int main() { return legacy::Keep{}.m() ? 0 : 1; }
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("redecl.cpp", src);
        let (unrooted, rooted) = parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let openings: Vec<_> =
                ast.namespace_defs().filter(|n| ast.first(n.decl) == legacy).collect();
            assert_eq!(openings.len(), 2);
            let cut = fe.sm.loc(
                fe.main_file.unwrap(),
                u32::try_from(src.find("struct Keep").unwrap()).unwrap(),
            );
            let segments = [
                OpeningWrapSegment {
                    opening: openings[0].decl,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: openings[1].decl,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: openings[1].decl,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0].decl, openings[1].decl],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let call = row(fe, src.rfind("mask(v)").unwrap(), RefRole::Expr);
            let acme = session.projected_ref_owner(call).unwrap();
            let u = requal_admissible(&session, call, acme, false).unwrap();
            let r = requal_admissible(&session, call, acme, true).unwrap();
            (spell(ast, &u, false), spell(ast, &r, true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");

        for prefix in [&unrooted, &rooted] {
            let edited = src
                .replace("namespace legacy {", "namespace acme {")
                .replace("struct Keep {", "}\nnamespace legacy {\nstruct Keep {")
                .replace("return mask(v); }\n};", &format!("return {prefix}mask(v); }}\n}};"));
            let edited_path = scratch.write("edited.cpp", &edited);
            parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
            clang(&edited_path, compat, true);
        }
    }
}

/// Builds a Kiln PCH snapshot for `pch_header`, restores it into `consumer`,
/// and runs `check` on the restored consumer TU with exact-site layout enabled.
fn with_restored_pch(
    scratch: &Scratch,
    pch_header: &str,
    consumer: &str,
    compat: u8,
    check: impl FnOnce(&Ast, &SourceManager, &kiln_pp::PpRecord, kiln_source::FileId),
) -> PathBuf {
    let hdr_path = scratch.write("mask_fwd.h", pch_header);
    let pch_path = scratch.0.join("mask_fwd.pch");
    let main_path = scratch.write("use.cpp", consumer);
    let pch_args = vec![
        "-std=c++20".to_owned(),
        format!("-fclang-compat={compat}"),
        "-fkiln-written-refs".to_owned(),
        "-fkiln-decl-extents".to_owned(),
        "-fkiln-pch-snapshot".to_owned(),
        "-x".to_owned(),
        "c++-header".to_owned(),
        hdr_path.to_str().unwrap().to_owned(),
        "-o".to_owned(),
        pch_path.to_str().unwrap().to_owned(),
    ];
    let code = kiln_driver::run(
        &pch_args,
        Io {
            stdout: Box::new(std::io::sink()),
            stderr: SharedWriter::new(std::io::sink()),
            stdin: Box::new(std::io::empty()),
        },
    );
    assert_eq!(code, 0, "compat {compat} PCH build failed");

    let pch_bytes = std::fs::read(&pch_path).unwrap();
    let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
    let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
    let roots_start =
        kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
    let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
    let sm: SourceManager = reader.get().expect("SourceManager");
    let interner: Arc<Interner> = reader.get().expect("Interner");
    let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    engine.snap_restore(&mut reader).expect("DiagEngine");
    let mut pp_opts = PpOptions::new(Std::Cxx20);
    pp_opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.snap_restore(&mut reader).expect("Preprocessor");
    let mut popts = ParseOptions {
        std: Std::Cxx20,
        written_refs: true,
        decl_extents: true,
        ..ParseOptions::default()
    };
    popts.clang_compat = u32::from(compat);
    let target =
        Target::from_triple(kiln_driver::toolchain::Target::host().triple).expect("host target");
    let mut sema = kiln_parse::new_sema(
        Arc::clone(&interner),
        &engine,
        target.clone(),
        &popts,
        ConstexprLimits::default(),
    );
    sema.snap_restore(&mut reader).expect("Sema");
    sema.ast.written_refs.begin_ns_layout();
    let main_id =
        sm.add_virtual(&main_path.to_string_lossy(), consumer.to_owned()).expect("main file");
    pp.enter_next_main_file(main_id).expect("enter main file");
    pp.record_directive_sites();
    let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
    assert_eq!(engine.error_count(), 0, "compat {compat}: consumer parse errors");
    check(&tu.ast, &sm, pp.record().expect("pp record"), main_id);
    hdr_path
}

/// Set comparison across a real PCH boundary (`[basic.lookup.unqual]`,
/// `[namespace.qual]`, `[over.match.best]`): forward declarations of both
/// `mask` overloads live in a precompiled header, definitions and `Keep::m()`
/// live in the consumer TU, and qualifying `mask(v)` to `legacy::`,
/// `::legacy::`, `acme::`, and `::acme::` (via `namespace acme { using
/// namespace legacy; }`) certifies with the canonical PCH entity IDs at compat
/// 19 and 22.
#[test]
fn redeclarations_across_pch_boundary_certify() {
    let pch_header = "\
#pragma once
namespace legacy {
bool mask(unsigned long v);
bool mask(unsigned long v, unsigned &i);
}
";
    let consumer = "\
namespace legacy {
inline bool mask(unsigned long v) { return v != 0; }
inline bool mask(unsigned long v, unsigned &i) { i = 0; return mask(v); }
}
namespace acme {
using namespace legacy;
}
namespace legacy {
struct Keep {
  unsigned long v = 1;
  bool m() const { return mask(v); }
};
}
int main() {
  legacy::Keep k{};
  unsigned i = 9;
  return (k.m() && acme::mask(1ul, i) && i == 0) ? 0 : 1;
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let hdr_path = with_restored_pch(
            &scratch,
            pch_header,
            consumer,
            compat,
            |ast, sm, record, main_id| {
                let session = RequalSession::new(ast, sm, record, &NsCounterfactual::NONE);
                let call_off = consumer.rfind("mask(v)").unwrap();
                let call_loc = sm.loc(main_id, u32::try_from(call_off).unwrap());
                let call = ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Expr && sm.expansion_loc(r.range.lo) == call_loc)
                            .then_some(id)
                    })
                    .expect("call row in consumer");

                let legacy = ns(ast, &["legacy"]);
                let acme = ns(ast, &["acme"]);
                let mask_decls: Vec<_> =
                    ast.lookup_local(legacy, name(ast, "mask")).iter_ordinary().collect();
                assert_eq!(mask_decls.len(), 2);
                for &d in &mask_decls {
                    assert_ne!(ast.first(d), d, "definition must redeclare PCH forward decl");
                }

                for (target_ns, expected_unrooted, expected_rooted) in
                    [(legacy, "legacy::", "::legacy::"), (acme, "acme::", "::acme::")]
                {
                    let u =
                        requal_admissible(&session, call, NsRef::Real(target_ns), false).unwrap();
                    let r =
                        requal_admissible(&session, call, NsRef::Real(target_ns), true).unwrap();
                    assert_eq!(spell(ast, &u, false), expected_unrooted);
                    assert_eq!(spell(ast, &r, true), expected_rooted);
                }
            },
        );

        let clang_pch = scratch.0.join(format!("clang-c{compat}.pch"));
        let compiler = format!("clang++-{compat}");
        if let Ok(out) = Command::new(&compiler)
            .args(["-std=c++20", "-x", "c++-header"])
            .arg(&hdr_path)
            .arg("-o")
            .arg(&clang_pch)
            .output()
        {
            assert!(
                out.status.success(),
                "{compiler} PCH failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            for prefix in ["acme::", "::acme::"] {
                let edited = consumer
                    .replace("return mask(v); }\n};", &format!("return {prefix}mask(v); }}\n}};"));
                let edited_path = scratch.write("use_edited.cpp", &edited);
                clang_with_args(
                    &edited_path,
                    &["-include-pch", clang_pch.to_str().unwrap()],
                    compat,
                    true,
                );
            }
        }
    }
}

/// Overloaded function templates and mixed template + non-template calls
/// (`[basic.lookup.unqual]`, `[namespace.qual]`, `[over.match.best]`): moving
/// the full overload set certifies; gaining an extra template in the target
/// namespace refuses with `QualifierUnstable`.
#[test]
fn overloaded_function_templates_certify_and_extra_template_refuses() {
    let header = "\
#pragma once
namespace legacy {
inline int pick(int v) { return v + 1; }
template<class T> inline int pick(T v) { return static_cast<int>(v) + 10; }
template<class T> inline int pick(T a, T b) { return static_cast<int>(a + b); }
struct Keep {
  int m1() const { return pick(5); }
  int m2() const { return pick(5.0); }
  int m3() const { return pick(5, 6); }
};
}
";
    let main_unsplit = "\
#include \"tpl.h\"
int main() {
  legacy::Keep k{};
  return (k.m1() == 6 && k.m2() == 15 && k.m3() == 11) ? 0 : 1;
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        scratch.write("tpl.h", header);
        let path = scratch.write("main.cpp", main_unsplit);
        let prefixes = parse_at_compat(&path, main_unsplit, compat, |fe, _, _| {
            let ast = fe.ast;
            let (session, _) = split_opening_at(fe, "tpl.h", header, "struct Keep", "acme");
            let mut out = Vec::new();
            for needle in ["pick(5);", "pick(5.0);", "pick(5, 6);"] {
                let loc = header_loc(fe, "tpl.h", header, needle);
                let call = row_at_loc(fe, loc, RefRole::Expr);
                let acme = session.projected_ref_owner(call).unwrap();
                let u = requal_admissible(&session, call, acme, false).unwrap();
                let r = requal_admissible(&session, call, acme, true).unwrap();
                out.push((spell(ast, &u, false), spell(ast, &r, true)));
            }
            out
        });
        assert_eq!(
            prefixes,
            vec![
                ("acme::".to_owned(), "::acme::".to_owned()),
                ("acme::".to_owned(), "::acme::".to_owned()),
                ("acme::".to_owned(), "::acme::".to_owned()),
            ]
        );

        let applied = Scratch::new();
        let edited_hdr = header
            .replace("namespace legacy {", "namespace acme {")
            .replace("struct Keep {", "}\nnamespace legacy {\nstruct Keep {")
            .replace("return pick(5);", "return acme::pick(5);")
            .replace("return pick(5.0);", "return ::acme::pick(5.0);")
            .replace("return pick(5, 6);", "return acme::pick(5, 6);");
        applied.write("tpl.h", &edited_hdr);
        let main_path = applied.write("main.cpp", main_unsplit);
        parse_at_compat(&main_path, main_unsplit, compat, |_, _, _| {});
        clang(&main_path, compat, true);
    }

    // Negative: extra function template in target namespace must refuse.
    let gained_tpl = "\
namespace legacy {
template<class T> inline int pick(T v) { return static_cast<int>(v) + 10; }
template<class T> inline int pick(T a, T b) { return static_cast<int>(a + b); }
}
namespace acme {
using namespace legacy;
template<class T> inline int pick(T* p) { return p ? 1 : 0; }
}
namespace legacy {
struct Keep {
  int m() const { return pick(5.0); }
};
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("gained_tpl.cpp", gained_tpl);
        parse_at_compat(&path, gained_tpl, compat, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let call = row(fe, gained_tpl.rfind("pick(5.0)").unwrap(), RefRole::Expr);
            let acme = NsRef::Real(ns(ast, &["acme"]));
            assert_eq!(
                requal_admissible(&session, call, acme, true),
                Err(RequalReason::QualifierUnstable)
            );
        });
    }
}

/// Overloads with default arguments (`[basic.lookup.unqual]`,
/// `[namespace.qual]`, `[over.match.best]`): moving the exact overload set
/// certifies; gaining a better-matching or ambiguous default-argument overload
/// refuses with `QualifierUnstable`.
#[test]
fn overloads_with_default_arguments_certify_and_gained_default_arg_refuses() {
    let header = "\
#pragma once
namespace legacy {
inline int calc(int a, int b = 10) { return a + b; }
inline int calc(double a) { return static_cast<int>(a) + 100; }
struct Keep {
  int m() const { return calc(5); }
};
}
";
    let main_src = "#include \"def.h\"\nint main() { return legacy::Keep{}.m() == 15 ? 0 : 1; }\n";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        scratch.write("def.h", header);
        let path = scratch.write("main.cpp", main_src);
        let prefix = parse_at_compat(&path, main_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let (session, _) = split_opening_at(fe, "def.h", header, "struct Keep", "acme");
            let loc = header_loc(fe, "def.h", header, "calc(5)");
            let call = row_at_loc(fe, loc, RefRole::Expr);
            let acme = session.projected_ref_owner(call).unwrap();
            let u = requal_admissible(&session, call, acme, false).unwrap();
            let r = requal_admissible(&session, call, acme, true).unwrap();
            assert_eq!(spell(ast, &u, false), "acme::");
            spell(ast, &r, true)
        });
        assert_eq!(prefix, "::acme::");

        let applied = Scratch::new();
        let edited_hdr = header
            .replace("namespace legacy {", "namespace acme {")
            .replace("struct Keep {", "}\nnamespace legacy {\nstruct Keep {")
            .replace("return calc(5);", "return ::acme::calc(5);");
        applied.write("def.h", &edited_hdr);
        let main_path = applied.write("main.cpp", main_src);
        parse_at_compat(&main_path, main_src, compat, |_, _, _| {});
        clang(&main_path, compat, true);
    }

    // Negative: target namespace gains an ambiguous default-argument overload.
    let gained_ambig = "\
namespace legacy {
inline int calc(int a) { return a + 1; }
inline int calc(int a, int b) { return a + b; }
}
namespace acme {
using legacy::calc;
inline int calc(int a, double b = 0.0) { return a + static_cast<int>(b) + 99; }
}
namespace legacy {
struct Keep {
  int m() const { return calc(5); }
};
}
int main() { return legacy::Keep{}.m() == 6 ? 0 : 1; }
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("ambig_def.cpp", gained_ambig);
        parse_at_compat(&path, gained_ambig, compat, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let call = row(fe, gained_ambig.rfind("calc(5)").unwrap(), RefRole::Expr);
            let acme = NsRef::Real(ns(ast, &["acme"]));
            assert_eq!(
                requal_admissible(&session, call, acme, true),
                Err(RequalReason::QualifierUnstable)
            );
        });
        // Confirm clang rejects the unguarded edit as ambiguous.
        let bad = gained_ambig.replace("return calc(5);", "return ::acme::calc(5);");
        clang(&scratch.write("ambig_def_bad.cpp", &bad), compat, false);
    }
}

/// `using`-declarations bringing overloads into scope (`[basic.lookup.unqual]`,
/// `[namespace.qual]`, `[over.match.best]`): qualifying through a namespace
/// that reaches the same `UsingShadow` set certifies; bypassing the shadow
/// directly to `impl::` or adding an extra overload in the target namespace
/// refuses with `QualifierUnstable`.
#[test]
fn using_declaration_overloads_certify_when_same_set_and_refuse_extra() {
    let src = "\
namespace impl {
inline bool mask(unsigned long v) { return v != 0; }
inline bool mask(unsigned long v, unsigned &i) { i = 0; return mask(v); }
}
namespace legacy {
using impl::mask;
}
namespace acme {
using namespace legacy;
}
namespace legacy {
struct Keep {
  unsigned long v = 1;
  bool m() const { return mask(v); }
};
}
int main() { return legacy::Keep{}.m() ? 0 : 1; }
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("ud.cpp", src);
        let (unrooted, rooted) = parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let call = row(fe, src.rfind("mask(v)").unwrap(), RefRole::Expr);
            let acme = NsRef::Real(ns(ast, &["acme"]));
            let u = requal_admissible(&session, call, acme, false).unwrap();
            let r = requal_admissible(&session, call, acme, true).unwrap();

            // Bypassing the `UsingShadow` directly to `impl::` changes the shadow identity
            // and refuses with `QualifierUnstable`.
            let impl_ns = NsRef::Real(ns(ast, &["impl"]));
            assert_eq!(
                requal_admissible(&session, call, impl_ns, true),
                Err(RequalReason::QualifierUnstable)
            );
            (spell(ast, &u, false), spell(ast, &r, true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");

        for prefix in [&unrooted, &rooted] {
            let edited =
                src.replace("return mask(v); }\n};", &format!("return {prefix}mask(v); }}\n}};"));
            let edited_path = scratch.write("ud_edited.cpp", &edited);
            parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
            clang(&edited_path, compat, true);
        }
    }

    // Negative: target namespace brings in an extra overload via `using`.
    let extra_using = "\
namespace impl {
inline int pick(int v) { return v + 1; }
inline int pick(int v, int w) { return v + w; }
}
namespace extra {
inline int pick(long v) { return static_cast<int>(v) + 99; }
}
namespace legacy {
using impl::pick;
}
namespace acme {
using namespace legacy;
using extra::pick;
}
namespace legacy {
struct Keep {
  int m() const { return pick(5); }
};
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("extra_using.cpp", extra_using);
        parse_at_compat(&path, extra_using, compat, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let call = row(fe, extra_using.rfind("pick(5)").unwrap(), RefRole::Expr);
            let acme = NsRef::Real(ns(ast, &["acme"]));
            assert_eq!(
                requal_admissible(&session, call, acme, true),
                Err(RequalReason::QualifierUnstable)
            );
        });
    }
}

/// Taking the address of an overloaded function (`&mask`,
/// `[basic.lookup.unqual]`, `[namespace.qual]`, `[over.over]`) compares the
/// full pre-edit and post-edit overload sets.
#[test]
fn address_of_overloaded_function_certifies_and_extra_refuses() {
    let header = "\
#pragma once
namespace legacy {
inline bool mask(unsigned long v) { return v != 0; }
inline bool mask(unsigned long v, unsigned &i) { i = 0; return mask(v); }
struct Keep {
  using Fn = bool (*)(unsigned long);
  Fn get() const { return &mask; }
};
}
";
    let main_src =
        "#include \"addr.h\"\nint main() { return legacy::Keep{}.get()(1ul) ? 0 : 1; }\n";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        scratch.write("addr.h", header);
        let path = scratch.write("main.cpp", main_src);
        let (unrooted, rooted) = parse_at_compat(&path, main_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let (session, _) = split_opening_at(fe, "addr.h", header, "struct Keep", "acme");
            let loc = header_loc(fe, "addr.h", header, "mask; }");
            let addr = row_at_loc(fe, loc, RefRole::Expr);
            let acme = session.projected_ref_owner(addr).unwrap();
            let u = requal_admissible(&session, addr, acme, false).unwrap();
            let r = requal_admissible(&session, addr, acme, true).unwrap();
            (spell(ast, &u, false), spell(ast, &r, true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");

        for prefix in [&unrooted, &rooted] {
            let applied = Scratch::new();
            let edited_hdr = header
                .replace("namespace legacy {", "namespace acme {")
                .replace("struct Keep {", "}\nnamespace legacy {\nstruct Keep {")
                .replace("return &mask;", &format!("return &{prefix}mask;"));
            applied.write("addr.h", &edited_hdr);
            let main_path = applied.write("main.cpp", main_src);
            parse_at_compat(&main_path, main_src, compat, |_, _, _| {});
            clang(&main_path, compat, true);
        }
    }

    // Negative: extra overload in target namespace refuses `&mask`.
    let extra_addr = "\
namespace legacy {
inline bool mask(unsigned long v) { return v != 0; }
inline bool mask(unsigned long v, unsigned &i) { i = 0; return mask(v); }
}
namespace acme {
using namespace legacy;
inline bool mask(int v) { return v == 0; }
}
namespace legacy {
struct Keep {
  using Fn = bool (*)(unsigned long);
  Fn get() const { return &mask; }
};
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("extra_addr.cpp", extra_addr);
        parse_at_compat(&path, extra_addr, compat, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let addr = row(fe, extra_addr.rfind("mask; }").unwrap(), RefRole::Expr);
            let acme = NsRef::Real(ns(ast, &["acme"]));
            assert_eq!(
                requal_admissible(&session, addr, acme, true),
                Err(RequalReason::QualifierUnstable)
            );
        });
    }
}

/// Negative soundness (`[namespace.qual]`, `[over.match.best]`): post-edit set
/// gains a better-matching or ambiguous overload -> refuses with
/// `QualifierUnstable` (and clang confirms the unguarded edit either silently
/// changes runtime behavior or fails to compile).
#[test]
fn gained_better_or_ambiguous_overload_refuses() {
    let gained_better = "\
namespace legacy {
inline int pick(int) { return 1; }
inline int pick(int, int) { return 2; }
}
namespace acme {
using legacy::pick;
inline int pick(long) { return 99; }
}
namespace legacy {
struct Keep {
  int m() const { return pick(1L); }
};
}
int main() { return legacy::Keep{}.m() == 1 ? 0 : 1; }
";
    let gained_ambig = "\
namespace legacy {
inline int pick(int) { return 1; }
inline int pick(int, int) { return 2; }
}
namespace acme {
using legacy::pick;
inline int pick(unsigned) { return 99; }
}
namespace legacy {
struct Keep {
  int m() const { return pick(1L); }
};
}
int main() { return legacy::Keep{}.m() == 1 ? 0 : 1; }
";
    for (label, src, edit_compiles_wrong) in
        [("gained-better", gained_better, true), ("gained-ambig", gained_ambig, false)]
    {
        for compat in [19, 22] {
            let scratch = Scratch::new();
            let path = scratch.write("neg.cpp", src);
            parse_at_compat(&path, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let call = row(fe, src.rfind("pick(1L)").unwrap(), RefRole::Expr);
                let acme = NsRef::Real(ns(ast, &["acme"]));
                assert_eq!(
                    requal_admissible(&session, call, acme, true),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat}"
                );
                assert_eq!(
                    requal_admissible(&session, call, acme, false),
                    Err(RequalReason::QualifierUnstable),
                    "{label} unrooted c{compat}"
                );
            });
            clang(&path, compat, true);
            let bad = src.replace("return pick(1L);", "return ::acme::pick(1L);");
            let bad_path = scratch.write("neg_bad.cpp", &bad);
            if edit_compiles_wrong {
                let exe = bad_path.with_extension(format!("c{compat}.wrong.run"));
                let compiler = format!("clang++-{compat}");
                if let Ok(out) = Command::new(&compiler)
                    .args(["-std=c++20"])
                    .arg(&bad_path)
                    .arg("-o")
                    .arg(&exe)
                    .output()
                {
                    assert!(out.status.success());
                    assert!(
                        !Command::new(&exe).status().unwrap().success(),
                        "{label} c{compat}: expected silent behavioral change"
                    );
                }
            } else {
                clang(&bad_path, compat, false);
            }
        }
    }
}

/// Positive soundness (`[over.match.best]`, `[basic.lookup.unqual]`,
/// `[namespace.qual]`): a split overload set where the selected overload
/// `mask(unsigned long)` moves to `acme` while the losing sibling
/// `mask(unsigned long, unsigned&)` and `Keep` stay in `legacy` satisfies
/// `selected ⊆ after ⊆ before`. Both `acme::mask(v)` and `::acme::mask(v)`
/// certify and execute cleanly under `clang++-19` and `clang++-22`, whereas
/// targeting `legacy` (which lost the selected overload, `selected ⊄ after`)
/// stays refused with `QualifierUnstable`.
#[test]
fn split_overload_set_certifies_and_runs() {
    let split_src = "\
namespace legacy {
inline bool mask(unsigned long v) { return v != 0; }
inline bool mask(unsigned long v, unsigned &i) { i = 0; return mask(v); }
struct Keep {
  unsigned long v = 1;
  bool m() const { return mask(v); }
};
}
int main() {
  legacy::Keep k{};
  unsigned i = 7;
  return (k.m() && legacy::mask(1ul, i) && i == 0) ? 0 : 1;
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("split_ovl.cpp", split_src);
        let (unrooted, rooted) = parse_at_compat(&path, split_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let opening = ast.namespace_defs().find(|n| ast.first(n.decl) == legacy).unwrap();
            let cut = fe.sm.loc(
                fe.main_file.unwrap(),
                u32::try_from(
                    split_src.find("inline bool mask(unsigned long v, unsigned").unwrap(),
                )
                .unwrap(),
            );
            let segments = [
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening.decl],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let call = row(fe, split_src.rfind("mask(v)").unwrap(), RefRole::Expr);
            let acme = session.projected_ref_owner(call).unwrap();
            // Targeting `legacy` loses the selected overload (`selected ⊄ after`) -> refuse.
            assert_eq!(
                requal_admissible(&session, call, NsRef::Real(legacy), true),
                Err(RequalReason::QualifierUnstable),
                "split overload losing winner c{compat}"
            );
            // Targeting `acme` satisfies `selected ⊆ after ⊆ before` -> certify.
            let u = requal_admissible(&session, call, acme, false).unwrap();
            assert_eq!(respell_admissible(&session, call, 0, acme, false).as_ref(), Ok(&u));
            assert_eq!(respell_admissible_projected(&session, call, 0, false).as_ref(), Ok(&u));
            let r = requal_admissible(&session, call, acme, true).unwrap();
            assert_eq!(respell_admissible(&session, call, 0, acme, true).as_ref(), Ok(&r));
            assert_eq!(respell_admissible_projected(&session, call, 0, true).as_ref(), Ok(&r));
            (spell(ast, &u, false), spell(ast, &r, true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");

        for prefix in [&unrooted, &rooted] {
            let edited = split_src
                .replace("namespace legacy {", "namespace acme {")
                .replace(
                    "inline bool mask(unsigned long v, unsigned &i) { i = 0; return mask(v); }",
                    &format!(
                        "}}\nnamespace legacy {{\ninline bool mask(unsigned long v, unsigned &i) {{ i = 0; return {prefix}mask(v); }}"
                    ),
                )
                .replace("return mask(v); }\n};", &format!("return {prefix}mask(v); }}\n}};"));
            let edited_path = scratch.write("split_ovl_edited.cpp", &edited);
            parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
            clang(&edited_path, compat, true);
        }
    }
}

/// Negative soundness (`[basic.lookup.argdep]`, `[over.match.best]`): ADL
/// candidates (namespace ADL and hidden friends) stay refused.
#[test]
fn adl_candidates_stay_refused() {
    let adl_ns_src = "\
namespace other {
struct Tag { operator int() const { return 1; } };
inline int probe(Tag) { return 1; }
}
namespace legacy {
inline int probe(int) { return 2; }
inline int probe(int, int) { return 3; }
struct Keep {
  int m(other::Tag t) const { return probe(t); }
};
}
int main() { return legacy::Keep{}.m({}) == 1 ? 0 : 1; }
";
    let adl_friend_src = "\
namespace other {
struct Tag {
  operator int() const { return 1; }
  friend int probe(Tag) { return 1; }
};
}
namespace legacy {
inline int probe(int) { return 2; }
inline int probe(int, int) { return 3; }
struct Keep {
  int m(other::Tag t) const { return probe(t); }
};
}
int main() { return legacy::Keep{}.m({}) == 1 ? 0 : 1; }
";
    for (label, src, expected_err) in [
        ("adl-ns", adl_ns_src, RequalReason::QualifierUnstable),
        ("adl-friend", adl_friend_src, RequalReason::HiddenEntity),
    ] {
        for compat in [19, 22] {
            let scratch = Scratch::new();
            let path = scratch.write("adl.cpp", src);
            parse_at_compat(&path, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let legacy = ns(ast, &["legacy"]);
                let opening = ast.namespace_defs().find(|n| ast.first(n.decl) == legacy).unwrap();
                let cut = fe.sm.loc(
                    fe.main_file.unwrap(),
                    u32::try_from(src.find("struct Keep").unwrap()).unwrap(),
                );
                let segments = [
                    OpeningWrapSegment {
                        opening: opening.decl,
                        start: None,
                        end: Some(cut),
                        side: SplitSide::Moved,
                    },
                    OpeningWrapSegment {
                        opening: opening.decl,
                        start: Some(cut),
                        end: None,
                        side: SplitSide::Retained,
                    },
                ];
                let session = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening.decl],
                    &segments,
                    ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                let call = row(fe, src.rfind("probe(t)").unwrap(), RefRole::Expr);
                assert_eq!(
                    requal_admissible(&session, call, NsRef::New(0), true),
                    Err(expected_err.clone()),
                    "{label} c{compat}"
                );
            });
        }
    }
}

/// Negative soundness (`[namespace.udir]`, `[basic.lookup.unqual]`): a
/// block-scope `using namespace` makes pre-edit unqualified lookup
/// unanswerable, so qualifying to a namespace with multiple overloads fails
/// closed with `QualifierUnstable`.
#[test]
fn block_using_directive_fails_closed() {
    let block_udir = "\
namespace legacy {
inline int pick(int) { return 1; }
inline int pick(int, int) { return 2; }
}
namespace extra {
inline int pick(long) { return 99; }
}
int use() {
  using namespace legacy;
  using namespace extra;
  return pick(1);
}
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("block_udir.cpp", block_udir);
        parse_at_compat(&path, block_udir, compat, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let call = row(fe, block_udir.rfind("pick(1)").unwrap(), RefRole::Expr);
            let legacy = NsRef::Real(ns(ast, &["legacy"]));
            assert_eq!(
                requal_admissible(&session, call, legacy, true),
                Err(RequalReason::QualifierUnstable),
                "block-scope using-directive c{compat}"
            );
        });
    }
}

fn assert_non_callee_split_refuses(label: &str, src: &str, cut_needle: &str) {
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("deduct.cpp", src);
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let opening = ast.namespace_defs().find(|n| ast.first(n.decl) == legacy).unwrap();
            let cut = fe
                .sm
                .loc(fe.main_file.unwrap(), u32::try_from(src.find(cut_needle).unwrap()).unwrap());
            let segments = [
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening.decl],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let arg = row(fe, src.rfind("g(f, 0)").unwrap() + 2, RefRole::Expr);
            let acme = session.projected_ref_owner(arg).unwrap();
            for rooted in [false, true] {
                assert_eq!(
                    requal_admissible(&session, arg, acme, rooted),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} rooted={rooted}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, arg, 0, rooted),
                    Err(RequalReason::QualifierUnstable),
                    "{label} projected c{compat} rooted={rooted}"
                );
            }
        });
        if let Some(orig_code) = clang_exit_code(&path, compat) {
            assert_eq!(orig_code, 2, "{label} c{compat} original exit code");
            let edited = src
                .replace("namespace legacy {", "namespace acme {")
                .replace(cut_needle, &format!("}}\nnamespace legacy {{\n{cut_needle}"))
                .replace("g(f, 0)", "g(acme::f, 0)");
            let bad_path = scratch.write("deduct_bad.cpp", &edited);
            assert_eq!(
                clang_exit_code(&bad_path, compat),
                Some(1),
                "{label} c{compat} edited exit code should silently flip from 2 to 1"
            );
        }
    }
}

/// Negative soundness (`[temp.deduct.call]/6`, `[over.over]`): splitting an
/// overload set used as a non-callee function argument (`g(f, 0)`) can turn a
/// non-deduced context into a deducible template argument and silently switch
/// overload selection of `g` from `2` to `1`. Every split variant (including
/// the 2-member case where `after == {selected}`) must refuse with
/// `QualifierUnstable`.
#[test]
fn non_callee_split_overload_set_refuses_for_deduction() {
    let cases = [
        (
            "extra-arity-split",
            "\
namespace legacy {
inline int f(char) { return 0; }
inline int f(int, int) { return 0; }
inline int f(int) { return 0; }
template <class T> int g(int (*)(T), int) { return 1; }
inline int g(int (*)(char), long) { return 2; }
struct Keep { int m() const { return g(f, 0); } };
}
int main() { return legacy::Keep{}.m(); }
",
            "inline int f(int) {",
        ),
        (
            "template-overload-split",
            "\
namespace legacy {
inline int f(char) { return 0; }
inline int f(int, int) { return 0; }
template <class U> int f(U *) { return 0; }
template <class T> int g(int (*)(T), int) { return 1; }
inline int g(int (*)(char), long) { return 2; }
struct Keep { int m() const { return g(f, 0); } };
}
int main() { return legacy::Keep{}.m(); }
",
            "template <class U> int f(U *) {",
        ),
        (
            "two-member-split-to-singleton",
            "\
namespace legacy {
inline int f(char) { return 0; }
inline int f(int) { return 0; }
template <class T> int g(int (*)(T), int) { return 1; }
inline int g(int (*)(char), long) { return 2; }
struct Keep { int m() const { return g(f, 0); } };
}
int main() { return legacy::Keep{}.m(); }
",
            "inline int f(int) {",
        ),
    ];
    for (label, src, cut_needle) in cases {
        assert_non_callee_split_refuses(label, src, cut_needle);
    }
}

/// Positive control (`[temp.deduct.call]/6`, `[basic.lookup.unqual]`,
/// `[namespace.qual]`): when the full non-callee overload set moves together
/// (`after == before`), both `g(acme::f, 0)` and `g(::acme::f, 0)` certify and
/// preserve exit code `2` under `clang++-19` and `clang++-22`.
#[test]
fn non_callee_full_overload_set_move_certifies_and_runs() {
    let src = "\
namespace legacy {
inline int f(char) { return 0; }
inline int f(int) { return 0; }
template <class T> int g(int (*)(T), int) { return 1; }
inline int g(int (*)(char), long) { return 2; }
struct Keep { int m() const { return g(f, 0); } };
}
int main() { return legacy::Keep{}.m(); }
";
    let cut_needle = "template <class T> int g";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("deduct_ok.cpp", src);
        let (unrooted, rooted) = parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let opening = ast.namespace_defs().find(|n| ast.first(n.decl) == legacy).unwrap();
            let cut = fe
                .sm
                .loc(fe.main_file.unwrap(), u32::try_from(src.find(cut_needle).unwrap()).unwrap());
            let segments = [
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening.decl],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let arg = row(fe, src.rfind("g(f, 0)").unwrap() + 2, RefRole::Expr);
            let acme = session.projected_ref_owner(arg).unwrap();
            let u = requal_admissible(&session, arg, acme, false).unwrap();
            let r = requal_admissible(&session, arg, acme, true).unwrap();
            (spell(ast, &u, false), spell(ast, &r, true))
        });
        assert_eq!(unrooted, "acme::");
        assert_eq!(rooted, "::acme::");

        if let Some(orig_code) = clang_exit_code(&path, compat) {
            assert_eq!(orig_code, 2, "c{compat} original exit code");
            for prefix in [&unrooted, &rooted] {
                let edited = src
                    .replace("namespace legacy {", "namespace acme {")
                    .replace(cut_needle, &format!("}}\nnamespace legacy {{\n{cut_needle}"))
                    .replace("g(f, 0)", &format!("g({prefix}f, 0)"));
                let edited_path = scratch.write("deduct_ok_edited.cpp", &edited);
                parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
                assert_eq!(
                    clang_exit_code(&edited_path, compat),
                    Some(2),
                    "c{compat} {prefix} must preserve exit code 2"
                );
            }
        }
    }
}

/// Negative soundness (`[namespace.udir]`, `[temp.deduct.call]/6`): a
/// block-scope `using`-directive makes pre-edit unqualified lookup unanswerable
/// for a non-callee overload-set argument (`g(f, 0)`), so qualifying `f` into
/// `legacy` (which drops `extra::f(int)` and silently flips `g` from `2` to
/// `1`) fails closed with `NoEvidence` for both unrooted and rooted spellings.
#[test]
fn non_callee_block_using_directive_refuses_no_evidence() {
    let src = "\
namespace legacy {
inline int f(char) { return 0; }
template <class T> int g(int (*)(T), int) { return 1; }
inline int g(int (*)(char), long) { return 2; }
}
namespace extra {
inline int f(int) { return 0; }
}
int use() {
  using namespace legacy;
  using namespace extra;
  return g(f, 0);
}
int main() { return use(); }
";
    for compat in [19, 22] {
        let scratch = Scratch::new();
        let path = scratch.write("block_udir_non_callee.cpp", src);
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let arg = row(fe, src.rfind("g(f, 0)").unwrap() + 2, RefRole::Expr);
            let legacy = NsRef::Real(ns(ast, &["legacy"]));
            for rooted in [false, true] {
                assert_eq!(
                    requal_admissible(&session, arg, legacy, rooted),
                    Err(RequalReason::NoEvidence),
                    "non-callee block using-directive c{compat} rooted={rooted}"
                );
            }
        });
        if let Some(orig_code) = clang_exit_code(&path, compat) {
            assert_eq!(orig_code, 2, "c{compat} original exit code");
            for prefix in ["legacy::", "::legacy::"] {
                let edited = src.replace("g(f, 0)", &format!("g({prefix}f, 0)"));
                let bad_path = scratch.write("block_udir_non_callee_bad.cpp", &edited);
                assert_eq!(
                    clang_exit_code(&bad_path, compat),
                    Some(1),
                    "c{compat} {prefix} should silently flip exit code from 2 to 1"
                );
            }
        }
    }
}
