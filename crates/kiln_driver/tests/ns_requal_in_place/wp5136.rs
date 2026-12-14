//! WP-5136: naming questions under an in-place namespace projection.
//! - Reduced from real code: respelling `detail::c` after `llvm::detail`
//!   is renamed in place does not read the text form or macro state of a
//!   member it does not move (`First` under `#ifndef NDEBUG`). Wrap
//!   segments and `rename_ns` move no member text; re-homing the namespace
//!   or moving a member keeps PP1/PP2 (`NotPlainText`, `MacroStateDiffers`).
//! - A written `using namespace detail;` whose nominee the split renames
//!   keeps nominating the renamed namespace: its respelling is certified when
//!   it nominates that namespace, and lookups through it keep their answer
//!   only while some respelling of it certifies (`[namespace.udir]/2`).

use kiln_ast::ns_lookup::NewNs;
use kiln_ast::written_refs::RefRole;
use kiln_driver::{
    OpeningWrapSegment, RequalSession, SplitSegmentRefusal, SplitSide, respell_admissible,
    respell_admissible_projected,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::*;

use RequalReason as R;

const REPRO: &str = "namespace llvm { namespace detail {
#ifndef NDEBUG
struct First {};
#endif
inline unsigned c(unsigned, unsigned);
} struct Stayer { static unsigned g() { return detail::c(1, 2); } }; }
";

const GUARDED_FIRST: &str = "#ifndef NDEBUG\nstruct First {};\n#endif\n";

/// The repro with `First` written as given.
fn with_first(first: &str) -> String {
    REPRO.replace(GUARDED_FIRST, first)
}

fn macro_first() -> String {
    format!("#define FIRST struct First {{}};\n{}", with_first("FIRST\n"))
}

fn at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, plus: usize) -> Loc {
    let offset = src.find(needle).unwrap_or_else(|| panic!("missing {needle}")) + plus;
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

fn row_at(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    needle: &str,
    plus: usize,
    role: RefRole,
) -> WrittenRefId {
    let loc = at(fe, src, needle, plus);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for {needle}"))
}

/// The callee row of `detail::c(1, 2)` in `Stayer::g`.
fn callee(fe: &FrontEnd<'_, '_>, src: &str) -> WrittenRefId {
    row_at(fe, src, "detail::c(1, 2)", "detail::".len(), RefRole::Expr)
}

/// `llvm::detail` renamed in place to `acme::detail` by wrap segments:
/// `llvm`'s one opening is split around `[from, end of close)`.
fn split_at<'a>(
    fe: &'a FrontEnd<'_, '_>,
    src: &str,
    from: &str,
    close: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let opening = opening(fe, "main.cpp", "llvm");
    let (lo, hi) = (at(fe, src, from, 0), at(fe, src, close, close.len()));
    let seg = |start, end, side| OpeningWrapSegment { opening, start, end, side };
    let segments = [
        seg(None, Some(lo), SplitSide::Retained),
        seg(Some(lo), Some(hi), SplitSide::Moved),
        seg(Some(hi), None, SplitSide::Retained),
    ];
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[opening],
        &segments,
        fe.ast.symbols().intern("acme"),
        &[],
    )
}

fn split_detail<'a>(
    fe: &'a FrontEnd<'_, '_>,
    src: &str,
    close: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    split_at(fe, src, "namespace detail", close)
}

fn syms(fe: &FrontEnd<'_, '_>, names: &[&str]) -> Vec<Symbol> {
    names.iter().map(|n| fe.ast.symbols().intern(n)).collect()
}

/// The split rename applied to the repro, with the call respelled.
fn split_edit(src: &str) -> String {
    src.replacen("namespace llvm { namespace detail {", "namespace acme { namespace detail {", 1)
        .replacen("} struct Stayer", "} } namespace llvm { struct Stayer", 1)
        .replacen("return detail::c", "return ::acme::detail::c", 1)
}

#[test]
fn in_place_rename_does_not_read_unmoved_member_text() {
    for (label, src) in [
        ("ifndef", REPRO.to_owned()),
        ("skipped", REPRO.replace("#ifndef", "#ifdef")),
        ("unconditional", with_first("struct First {};\n")),
        ("macro member", macro_first()),
    ] {
        let sources = Sources::new("", &src);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let pp = fe.pp.record().unwrap();
                let c = callee(fe, &src);
                let ctx = format!("{label} c{compat}");
                let split = split_detail(fe, &src, "unsigned);\n}")
                    .unwrap_or_else(|e| panic!("{ctx}: {e:?}"));
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible_projected(&split, c, 1, rooted),
                        Ok(syms(fe, &["acme", "detail"])),
                        "{ctx}, split, rooted={rooted}"
                    );
                }
                let detail = opening(fe, "main.cpp", "detail");
                let acme = ast.symbols().intern("acme");
                let whole =
                    RequalSession::with_retained_openings(ast, fe.sm, pp, &[detail], acme, &[])
                        .unwrap_or_else(|e| panic!("{ctx}: {e:?}"));
                let tu = NsRef::Real(ast.tu);
                assert_eq!(respell_admissible(&whole, c, 0, tu, false), Ok(vec![]), "{ctx}");
                assert_eq!(
                    respell_admissible_projected(&whole, c, 1, true),
                    Ok(syms(fe, &["acme", "detail"])),
                    "{ctx}, whole opening"
                );
                let path = syms(fe, &["llvm", "impl"]);
                let cf = NsCounterfactual { rename_ns: &[(detail, &path)], ..Default::default() };
                let renamed = RequalSession::new(ast, fe.sm, pp, &cf);
                let target = NsRef::Real(ast.primary_context(detail));
                assert_eq!(respell_admissible(&renamed, c, 1, target, false), Ok(path), "{ctx}");
            });
            Sources::new("", &split_edit(&src)).check(compat, |_| {});
        }
    }
}

/// Twin: the macro state the naming question does read. The new root is a
/// macro at the call, or the qualifier is written by a macro.
#[test]
fn macro_state_the_naming_question_reads_still_refuses() {
    let defined = REPRO.replace("} struct Stayer", "}\n#define acme hidden\nstruct Stayer");
    let spelled = format!("#define DETAIL detail\n{}", REPRO.replace("detail::c(", "DETAIL::c("));
    for compat in ["19", "22"] {
        Sources::new("", &defined).check(compat, |fe| {
            let split =
                split_detail(fe, &defined, "inline unsigned c(unsigned, unsigned);\n}").unwrap();
            let acme = fe.ast.symbols().intern("acme");
            assert_eq!(
                respell_admissible_projected(&split, callee(fe, &defined), 1, true),
                Err(R::QualifierIsMacro(acme)),
                "c{compat}"
            );
        });
        Sources::new("", &spelled).check(compat, |fe| {
            let split = split_detail(fe, &spelled, "unsigned);\n}").unwrap();
            let c = row_at(fe, &spelled, "DETAIL::c(1, 2)", "DETAIL::".len(), RefRole::Expr);
            let detail_macro = fe.ast.symbols().intern("DETAIL");
            assert_eq!(
                respell_admissible_projected(&split, c, 1, true),
                Err(R::QualifierIsMacro(detail_macro)),
                "c{compat}"
            );
        });
    }
}

/// Twin: a move of `detail` or of its members is a cut and paste, and
/// keeps PP1/PP2 for the moved text (reported as `NoEvidence`). Re-homing
/// `detail` moves every opening, so a directive in its body refuses; moving
/// `First` checks `First`'s own text only.
#[test]
fn moving_detail_or_its_members_still_requires_movable_text() {
    let inner = with_first("struct First {\n#ifndef NDEBUG\nint x;\n#endif\n};\n");
    for (label, src, member_refused) in [
        ("ifndef", REPRO.to_owned(), false),
        ("inner ifndef", inner, true),
        ("macro member", macro_first(), false),
        ("unconditional", with_first("struct First {};\n"), false),
    ] {
        let sources = Sources::new("", &src);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let pp = fe.pp.record().unwrap();
                let ctx = format!("{label} c{compat}");
                let c = callee(fe, &src);
                let detail_op = opening(fe, "main.cpp", "detail");
                let detail = ast.primary_context(detail_op);
                let acme = ast.symbols().intern("acme");
                let new_ns = [NewNs { parent: NsRef::Real(ast.tu), name: acme, inline: false }];
                let rehome = [(detail, NsRef::New(0))];
                let cf =
                    NsCounterfactual { new_ns: &new_ns, rehome_ns: &rehome, ..Default::default() };
                let refusal = match label {
                    "macro member" => {
                        Some(NsViewError::MacroStateDiffers(ast.symbols().intern("FIRST")))
                    }
                    "unconditional" => None,
                    _ => Some(NsViewError::NotPlainText(detail_op)),
                };
                assert_eq!(NamespaceLookupAt::new(ast, fe.sm, &cf).err(), refusal, "{ctx}");
                if refusal.is_some() {
                    let session = RequalSession::new(ast, fe.sm, pp, &cf);
                    assert_eq!(
                        respell_admissible(&session, c, 1, NsRef::Real(detail), true),
                        Err(R::NoEvidence),
                        "{ctx}, rehome"
                    );
                }

                let first_name = ast.symbols().intern("First");
                let first = ast
                    .members(detail)
                    .find(|&d| ast.decls.get(d).name().as_ident() == Some(first_name))
                    .unwrap();
                let llvm = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "llvm")));
                let add = [(llvm, first)];
                let remove = [(NsRef::Real(detail), first)];
                let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
                let places = [(first, at(fe, &src, "struct Stayer", 0))];
                let moved = RequalSession::with_placements(ast, fe.sm, pp, &cf, &places)
                    .and_then(|s| respell_admissible(&s, c, 1, NsRef::Real(detail), true));
                let expected = if member_refused {
                    Err(R::NoEvidence)
                } else {
                    Ok(syms(fe, &["llvm", "detail"]))
                };
                assert_eq!(moved, expected, "{ctx}, member move");
            });
        }
    }
}

const UDIR: &str = "namespace llvm { namespace detail { void c(); } using namespace detail; \
namespace other { void o(); } using namespace other; void u() { c(); o(); } }\n";

/// `[namespace.udir]/2`, `[basic.lookup.unqual]/2`: the directive contract.
/// A written `using namespace detail;` whose nominee the split renames
/// keeps nominating `acme::detail`, so `c()` keeps finding `detail::c`. Its spelling
/// as written refuses; a respelling that nominates `acme::detail` is
/// certified; one that nominates no namespace refuses. A directive the
/// split does not touch keeps its answers.
#[test]
fn renamed_nominee_directive_keeps_nominating_the_renamed_namespace() {
    let sources = Sources::new("", UDIR);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let split = split_detail(fe, UDIR, "void c(); }").unwrap();
            let directive = |name: &str| {
                let needle = format!("using namespace {name}");
                row_at(fe, UDIR, &needle, "using namespace ".len(), RefRole::UsingDirective)
            };
            let expr = |needle: &str| row_at(fe, UDIR, needle, 0, RefRole::Expr);
            let (detail, other) = (directive("detail"), directive("other"));
            assert_eq!(respell_admissible(&split, detail, 0, tu, false), Err(R::QualifierUnstable));
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible_projected(&split, detail, 0, rooted),
                    Ok(syms(fe, &["acme"])),
                    "c{compat}, rooted={rooted}"
                );
            }
            // `llvm::other::detail` nominates no namespace.
            let other_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "other")));
            assert_eq!(
                respell_admissible(&split, detail, 0, other_ns, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(respell_admissible(&split, expr("c(); o()"), 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible(&split, other, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible(&split, expr("o(); } }"), 0, tu, false), Ok(vec![]));

            // The whole opening moves: the directive moves with its nominee.
            let llvm = opening(fe, "main.cpp", "llvm");
            let acme = ast.symbols().intern("acme");
            let pp = fe.pp.record().unwrap();
            let whole =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[llvm], acme, &[]).unwrap();
            assert_eq!(respell_admissible(&whole, detail, 0, tu, false), Ok(vec![]));
            assert_eq!(respell_admissible(&whole, expr("c(); o()"), 0, tu, false), Ok(vec![]));
        });
        for spelling in ["::acme::detail", "acme::detail"] {
            let edited = UDIR
                .replacen(
                    "namespace llvm { namespace detail",
                    "namespace acme { namespace detail",
                    1,
                )
                .replacen(
                    "void c(); } using namespace detail;",
                    &format!("void c(); }} }} namespace llvm {{ using namespace {spelling};"),
                    1,
                );
            Sources::new("", &edited).check(compat, |_| {});
        }
    }
}

/// Twin (`[namespace.udir]/2`, `[basic.lookup.qual]`): from `llvm`,
/// `acme::detail` binds `llvm::acme::detail`, a different namespace, so
/// only the rooted respelling is certified.
#[test]
fn directive_respelling_that_binds_a_different_namespace_refuses() {
    let src = "namespace llvm { namespace acme { namespace detail { } } \
namespace detail { void c(); } using namespace detail; void u() { c(); } }\n";
    let sources = Sources::new("", src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let split = split_at(fe, src, "namespace detail { void", "void c(); }").unwrap();
            let detail = row_at(fe, src, "detail; void u", 0, RefRole::UsingDirective);
            assert_eq!(
                respell_admissible_projected(&split, detail, 0, false),
                Err(R::QualifierUnstable),
                "c{compat}"
            );
            assert_eq!(
                respell_admissible_projected(&split, detail, 0, true),
                Ok(syms(fe, &["acme"])),
                "c{compat}"
            );
        });
    }
}

/// The directive row of the only using-directive written in `needle`.
fn directive_in(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> WrittenRefId {
    (0..needle.len())
        .find_map(|plus| {
            let loc = at(fe, src, needle, plus);
            fe.ast.written_refs.iter().find_map(|(id, r)| {
                (r.role == RefRole::UsingDirective && r.range.lo == loc).then_some(id)
            })
        })
        .unwrap_or_else(|| panic!("missing directive row in {needle}"))
}

/// The split's old root moves as a whole, under both session builders.
fn whole_root_sessions<'a>(
    fe: &'a FrontEnd<'_, '_>,
) -> [(&'static str, RequalSession<'a, 'static>); 2] {
    let (ast, pp) = (fe.ast, fe.pp.record().unwrap());
    let llvm = opening(fe, "main.cpp", "llvm");
    let acme = ast.symbols().intern("acme");
    let segment =
        OpeningWrapSegment { opening: llvm, start: None, end: None, side: SplitSide::Moved };
    [
        (
            "retained openings",
            RequalSession::with_retained_openings(ast, fe.sm, pp, &[llvm], acme, &[]).unwrap(),
        ),
        (
            "split segments",
            RequalSession::with_split_segments(ast, fe.sm, pp, &[llvm], &[segment], acme, &[])
                .unwrap(),
        ),
    ]
}

const OLD_ROOT: &str = "namespace llvm { namespace detail { void c(); } }\nusing namespace llvm;\nvoid u() { detail::c(); }\n";

/// (d) `[namespace.udir]/2`, `[basic.lookup.qual]`: the nominee is the
/// split's old root, so its name changes (`llvm` becomes `acme`). The
/// respelling replaces the whole nomination: `replaced` is one past the
/// qualifier and the target is the renamed nominee, giving
/// `using namespace acme;`. That respelling certifies, so `detail::c()`
/// keeps finding `c` through the directive.
#[test]
fn old_root_nominee_directive_respells_to_the_renamed_root() {
    let sources = Sources::new("", OLD_ROOT);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let dir = directive_in(fe, OLD_ROOT, "llvm;");
            let call = row_at(fe, OLD_ROOT, "detail::c()", "detail::".len(), RefRole::Expr);
            for (label, session) in whole_root_sessions(fe) {
                let ctx = format!("c{compat}, {label}");
                assert_eq!(
                    respell_admissible(&session, dir, 0, tu, false),
                    Err(R::QualifierUnstable),
                    "{ctx}"
                );
                assert_eq!(
                    respell_admissible_projected(&session, dir, 0, false),
                    Err(R::QualifierUnstable),
                    "{ctx}"
                );
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible_projected(&session, dir, 1, rooted),
                        Ok(syms(fe, &["acme"])),
                        "{ctx}, rooted={rooted}"
                    );
                }
                assert_eq!(
                    respell_admissible(&session, dir, 2, tu, false),
                    Err(R::UnsupportedForm),
                    "{ctx}"
                );
                // The whole nomination replaced by a namespace that is not the nominee.
                assert_eq!(
                    respell_admissible(&session, dir, 1, tu, false),
                    Err(R::UnsupportedForm),
                    "{ctx}"
                );
                assert_eq!(respell_admissible(&session, call, 0, tu, false), Ok(vec![]), "{ctx}");
            }
        });
        Sources::new("", &OLD_ROOT.replace("llvm", "acme")).check(compat, |_| {});
    }
}

/// `[namespace.udir]/2`: no respelling of the directive certifies when the
/// renamed root is a macro at the directive. The directive dangles, so the
/// lookup through it refuses as before the projection kept renamed
/// nominees.
#[test]
fn directive_without_a_certifiable_respelling_dangles() {
    let src =
        OLD_ROOT.replace("using namespace llvm;", "#define acme hidden\nusing namespace llvm;");
    let sources = Sources::new("", &src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let dir = directive_in(fe, &src, "llvm;");
            let call = row_at(fe, &src, "detail::c()", "detail::".len(), RefRole::Expr);
            for (label, session) in whole_root_sessions(fe) {
                let ctx = format!("c{compat}, {label}");
                // The dangling directive's row answers as before the
                // projection kept renamed nominees.
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible_projected(&session, dir, 1, rooted),
                        Err(R::QualifierUnstable),
                        "{ctx}, rooted={rooted}"
                    );
                }
                assert_eq!(
                    respell_admissible(&session, call, 0, tu, false),
                    Err(R::NoEvidence),
                    "{ctx}"
                );
            }
        });
    }
}

/// (a) `[namespace.udir]/2`, `[basic.lookup.unqual]/2`: a directive written
/// by a macro is not respelled, so it dangles and `c()` refuses.
#[test]
fn macro_written_directive_still_dangles() {
    let src = "#define USE_DETAIL using namespace detail;\n\
namespace llvm { namespace detail { void c(); } USE_DETAIL void u() { c(); } }\n";
    let sources = Sources::new("", src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let split = split_at(fe, src, "namespace detail {", "void c(); }").unwrap();
            let call = row_at(fe, src, "c(); } }", 0, RefRole::Expr);
            assert_eq!(
                respell_admissible(&split, call, 0, tu, false),
                Err(R::NoEvidence),
                "c{compat}"
            );
        });
    }
}

/// (b) `[namespace.udir]/2`, `[basic.lookup.qual]`: a qualified directive
/// `using namespace llvm::detail;` respells its qualifier (`replaced = 1`).
#[test]
fn qualified_directive_respells_its_qualifier() {
    let src = "namespace llvm { namespace detail { void c(); } void k(); }\n\
using namespace llvm::detail;\nvoid u() { c(); }\n";
    let sources = Sources::new("", src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let split = split_detail(fe, src, "void c(); }").unwrap();
            let dir = directive_in(fe, src, "llvm::detail;");
            assert_eq!(
                respell_admissible_projected(&split, dir, 1, false),
                Ok(syms(fe, &["acme"])),
                "c{compat}"
            );
            assert_eq!(
                respell_admissible(&split, dir, 0, tu, false),
                Err(R::QualifierUnstable),
                "c{compat}"
            );
            let call = row_at(fe, src, "c(); }\n", 0, RefRole::Expr);
            assert_eq!(respell_admissible(&split, call, 0, tu, false), Ok(vec![]), "c{compat}");
        });
        let edited = src
            .replacen(
                "namespace llvm { namespace detail { void c(); }",
                "namespace acme { namespace detail { void c(); } } namespace llvm {",
                1,
            )
            .replacen("llvm::detail;", "acme::detail;", 1);
        Sources::new("", &edited).check(compat, |_| {});
    }
}

/// (c) `[namespace.udir]/2`, `[basic.lookup.unqual]/2`: after the move, the
/// directive's text finds the global `::detail` instead, a different
/// namespace, so the spelling as written refuses. The rooted respelling
/// nominates `acme::detail`, and `c()` keeps finding the moved `c`.
#[test]
fn directive_text_shadowed_by_a_global_namespace_refuses_as_written() {
    let src = "namespace detail { void c(int); }\n\
namespace llvm { namespace detail { void c(); } using namespace detail; void u() { c(); } }\n";
    let sources = Sources::new("", src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let split = split_at(fe, src, "namespace detail { void c()", "void c(); }").unwrap();
            let dir = directive_in(fe, src, "detail; void u");
            assert_eq!(
                respell_admissible(&split, dir, 0, tu, false),
                Err(R::QualifierUnstable),
                "c{compat}"
            );
            assert_eq!(
                respell_admissible_projected(&split, dir, 0, true),
                Ok(syms(fe, &["acme"])),
                "c{compat}"
            );
            let call = row_at(fe, src, "c(); } }", 0, RefRole::Expr);
            assert_eq!(respell_admissible(&split, call, 0, tu, false), Ok(vec![]), "c{compat}");
        });
    }
}

/// Regression guard for the session check's cost: only directives whose
/// original nominee is a namespace of a split opening's tree are candidates
/// (WP-5160: the split renames such a nominee or can divide it), so a session
/// in which no directive nominates into that tree resolves no directive's
/// nomination. A directive that nominates a namespace outside the tree is
/// not a candidate.
#[test]
fn only_directives_that_nominate_into_the_split_tree_are_candidates() {
    use kiln_ast::ns_lookup::SplitSegment;
    use std::collections::HashSet;
    // The appended directive nominates a namespace outside `llvm`.
    let outside = format!("{UDIR}namespace out {{ }}\nusing namespace out;\n");
    let sources = Sources::new("", &outside);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let llvm = opening(fe, "main.cpp", "llvm");
            let acme = ast.symbols().intern("acme");
            let dir = |needle: &str| {
                let id = directive_in(fe, UDIR, needle);
                (id, ast.written_refs.get(id).enclosing.unwrap())
            };
            let (detail, other) = (dir("detail; namespace"), dir("other; void"));
            let segments = |from: &str, close: &str| {
                let (lo, hi) = (at(fe, UDIR, from, 0), at(fe, UDIR, close, close.len()));
                let seg = |start, end, side| SplitSegment { opening: llvm, start, end, side };
                [
                    seg(None, Some(lo), SplitSide::Retained),
                    seg(Some(lo), Some(hi), SplitSide::Moved),
                    seg(Some(hi), None, SplitSide::Retained),
                ]
            };
            let candidates = |segs: &[SplitSegment]| {
                NamespaceLookupAt::with_split_segments(ast, fe.sm, segs, acme, &[])
                    .unwrap()
                    .split_renamed_directive_candidates()
            };
            let ctx = format!("c{compat}");
            // `llvm::detail` moves whole; `llvm::other` stays in the tree.
            let both = [detail, other];
            assert_eq!(candidates(&segments("namespace detail", "void c(); }")), both, "{ctx}");
            // Only `llvm::other` moves.
            assert_eq!(candidates(&segments("namespace other", "void o(); }")), both, "{ctx}");
            // Neither nominee moves, but both are in the divided tree.
            assert_eq!(candidates(&segments("void u()", "c(); o(); }")), both, "{ctx}");
            // The whole opening moves: both nominees are renamed.
            let whole = NamespaceLookupAt::with_opening_split(
                ast,
                fe.sm,
                &HashSet::from([llvm]),
                acme,
                &[],
            )
            .unwrap();
            assert_eq!(whole.split_renamed_directive_candidates(), [detail, other], "{ctx}");
            // A view that is not a split projection has none.
            let plain = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
            assert!(plain.split_renamed_directive_candidates().is_empty(), "{ctx}");
        });
    }
}
