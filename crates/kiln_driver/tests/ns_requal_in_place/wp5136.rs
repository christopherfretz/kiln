//! WP-5136: naming questions under an in-place namespace projection.
//! - Reduced from real code: respelling `detail::c` after `llvm::detail`
//!   is renamed in place does not read the text form or macro state of a
//!   member it does not move (`First` under `#ifndef NDEBUG`). Wrap
//!   segments and `rename_ns` move no member text; re-homing the namespace
//!   or moving a member keeps PP1/PP2 (`NotPlainText`, `MacroStateDiffers`).
//! - A written `using namespace detail;` whose nominee the split renames
//!   keeps nominating the renamed namespace: its respelling is certified when
//!   it nominates that namespace, and lookups through it keep their answer.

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

/// The directive contract: a written `using namespace detail;` whose
/// nominee the split renames keeps nominating `acme::detail`. Its spelling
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

/// Twin: from `llvm`, `acme::detail` binds `llvm::acme::detail`, a
/// different namespace, so only the rooted respelling is certified.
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
