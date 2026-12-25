//! Unresolved-opening independence proofs for guarded using-directive pairs
//! (`[namespace.def.inline]`, `[namespace.unnamed]`, `[namespace.alias]`,
//! `[namespace.udir]`, `[basic.lookup.unqual]`, `[namespace.memdef]/2`,
//! `[basic.link]/6`, `[cpp.pre]`, `[module.import]`, `[dcl.link]`,
//! `[module.interface]`; WP-5254).

use std::process::Command;
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::{
    AddedUsingDirective, Io, OpeningWrapSegment, SharedWriter, SplitDirectivePair,
    SplitGuardedImport, SplitOpeningIndependence, SplitSide,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, PpRecord, Preprocessor, RecordCarry};
use kiln_sema::target::Target;
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, SourceManager};

use super::member::clang;
use super::*;

const GUARD_ID: u64 = 0x5254;

const KEEP_HEADER: &str = "\
namespace legacy {
  namespace cl {
    struct Node {};
    void keep();
  }
}
";

const BASE_MAIN: &str = "\
#include \"early.h\"
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
";

fn multi_sources(files: &[(&str, &str)], main_src: &str) -> Sources {
    let sources = Sources::new("", main_src);
    for &(name, content) in files {
        std::fs::write(sources.0.join(name), content).unwrap();
    }
    sources
}

fn loc_in_main(fe: &FrontEnd<'_, '_>, source: &str, spelling: &str, token: &str) -> Loc {
    let offset = source.rfind(spelling).unwrap_or_else(|| panic!("missing {spelling}"))
        + spelling.find(token).unwrap_or_else(|| panic!("missing {token} in {spelling}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

fn ref_in_main(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    spelling: &str,
    token: &str,
    role: RefRole,
) -> WrittenRefId {
    let at = loc_in_main(fe, source, spelling, token);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| (row.range.lo == at && row.role == role).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for {token} in {spelling}"))
}

fn directive_in_main(fe: &FrontEnd<'_, '_>, source: &str, spelling: &str, token: &str) -> DeclId {
    let id = ref_in_main(fe, source, spelling, token, RefRole::UsingDirective);
    fe.ast.written_refs.get(id).enclosing.unwrap()
}

fn openings_in_file(fe: &FrontEnd<'_, '_>, file: &str, name: &str) -> Vec<DeclId> {
    fe.ast
        .namespace_defs()
        .filter(|n| {
            let Some((id, _)) = fe.sm.offset_of(fe.sm.expansion_loc(n.namespace_kw)) else {
                return false;
            };
            Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == file)
                && fe
                    .ast
                    .decls
                    .get(n.decl)
                    .name()
                    .as_ident()
                    .is_some_and(|s| fe.ast.symbols().as_str(s) == name)
        })
        .map(|n| n.decl)
        .collect()
}

fn moved(opening: DeclId) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side: SplitSide::Moved }
}

fn build_pair_session<'a>(
    fe: &'a FrontEnd<'a, '_>,
    source: &str,
    moved_openings: &[DeclId],
    retained_directive_spelling: (&str, &str),
    retained_path: &[&str],
    guard_before: Option<&str>,
) -> RequalSession<'a, 'static> {
    let sym = |name| fe.ast.symbols().intern(name);
    let root = [sym("mason")];
    let retained: Vec<_> = retained_path.iter().copied().map(sym).collect();
    let mut guard_target = vec![root[0]];
    guard_target.extend(retained.iter().skip(1).copied());
    let ret_dir =
        directive_in_main(fe, source, retained_directive_spelling.0, retained_directive_spelling.1);
    let segments: Vec<_> = moved_openings.iter().copied().map(moved).collect();
    let added = [AddedUsingDirective {
        at: loc_in_main(fe, source, retained_directive_spelling.0, ""),
        written: &root,
        rooted: true,
        target: &root,
        at_boundary: None,
    }];
    RequalSession::with_split_directive_pair(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        (moved_openings, &segments),
        root[0],
        &added,
        SplitDirectivePair {
            retained_directive: ret_dir,
            retained: &retained,
            guard: guard_before.map(|before| SplitGuardedImport {
                at: loc_in_main(fe, source, before, ""),
                target: &guard_target,
                id: GUARD_ID,
            }),
        },
    )
    .unwrap_or_else(|err| panic!("with_split_directive_pair failed: {err:?}"))
}

#[test]
fn unrelated_earlier_opening_is_independent_and_cl_twin_is_affected() {
    let sys_header = "namespace legacy { namespace sys { int unrelated; } }\n";
    let cl_header = "namespace legacy { namespace cl { int unrelated; } }\n";
    for compat in ["19", "22"] {
        // Positive fixture: unrelated `legacy::sys` marked unresolved -> Independent.
        multi_sources(&[("early.h", sys_header), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let early_sys = opening(fe, "early.h", "sys");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                let cl_nns = ref_in_main(fe, BASE_MAIN, "void cl::keep()", "cl", RefRole::Nns);

                for guard in [None, Some("void cl::keep() {}")] {
                    let session = build_pair_session(
                        fe,
                        BASE_MAIN,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        guard,
                    );
                    for u in [early_legacy, early_sys] {
                        assert_eq!(
                            session.split_directive_pair_independence(&[u], &[keep_redecl]),
                            SplitOpeningIndependence::Independent,
                            "c{compat}, guard={guard:?}, u={u:?}"
                        );
                        assert_eq!(
                            session.split_directive_pair_independence(&[u], &[cl_nns]),
                            SplitOpeningIndependence::Independent,
                            "c{compat}, guard={guard:?}, nns, u={u:?}"
                        );
                    }
                }
            },
        );

        // Twin: change `sys` to `cl` (both omitted and moved) -> Affected.
        multi_sources(&[("early.h", cl_header), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let early_cl = opening(fe, "early.h", "cl");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);

                for (moved_ops, guard) in [
                    (vec![main_moved], None),
                    (vec![main_moved], Some("void cl::keep() {}")),
                    (vec![early_legacy, main_moved], None),
                ] {
                    let session = build_pair_session(
                        fe,
                        BASE_MAIN,
                        &moved_ops,
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        guard,
                    );
                    for u in [early_legacy, early_cl] {
                        assert_eq!(
                            session.split_directive_pair_independence(&[u], &[keep_redecl]),
                            SplitOpeningIndependence::Affected(vec![u]),
                            "c{compat}, moved={moved_ops:?}, guard={guard:?}, u={u:?}"
                        );
                    }
                }
            },
        );
    }
}

#[test]
fn inline_namespace_control_and_colliding_twin() {
    let control = "namespace legacy { inline namespace v1 { namespace sys { int unrelated; } } }\n";
    let colliding =
        "namespace legacy { inline namespace v1 { namespace cl { int colliding; } } }\n";
    let main_after_cl = "\
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
#include \"early.h\"
";

    for compat in ["19", "22"] {
        // Control: inline namespace carrying only `sys` -> Independent.
        multi_sources(&[("early.h", control), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                for guard in [None, Some("void cl::keep() {}")] {
                    let session = build_pair_session(
                        fe,
                        BASE_MAIN,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        guard,
                    );
                    assert_eq!(
                        session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                        SplitOpeningIndependence::Independent,
                        "c{compat}, inline control, guard={guard:?}"
                    );
                }
            },
        );

        // Twin 1: `inline namespace v1 { namespace cl { ... } }` reaches `cl` through
        // inline `v1` -> Affected.
        multi_sources(&[("early.h", colliding), ("keep.h", KEEP_HEADER)], main_after_cl).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let early_v1 = opening(fe, "early.h", "v1");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_after_cl, "void cl::keep()", "keep", RefRole::Redecl);
                for guard in [None, Some("void cl::keep() {}")] {
                    let session = build_pair_session(
                        fe,
                        main_after_cl,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        guard,
                    );
                    for u in [early_legacy, early_v1] {
                        assert_eq!(
                            session.split_directive_pair_independence(&[u], &[keep_redecl]),
                            SplitOpeningIndependence::Affected(vec![u]),
                            "c{compat}, inline cl twin, guard={guard:?}, u={u:?}"
                        );
                    }
                }
            },
        );
    }
}

#[test]
fn inline_namespace_omitted_reopen_and_consistency_twins() {
    let inline_keep =
        "namespace legacy { inline namespace v1 { namespace cl { void keep(); } } }\n";
    let omitted_inline_reopen = "namespace legacy { namespace cl { int extra; } }\n";
    let inline_drop_early = "namespace legacy { inline namespace v1 { int a; } }\n";
    let inline_drop_keep = "\
namespace legacy {
  namespace v1 { int b; }
  namespace cl { void keep(); }
}
";
    let main_inline_nominee = "\
#include \"keep.h\"
#include \"early.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
";

    for compat in ["19", "22"] {
        // Twin 2: omitted-inline reopen of `legacy::v1::cl` -> Affected.
        multi_sources(
            &[("early.h", omitted_inline_reopen), ("keep.h", inline_keep)],
            main_inline_nominee,
        )
        .check(compat, |fe| {
            let early_legacy = opening(fe, "early.h", "legacy");
            let main_moved = opening(fe, "main.cpp", "legacy");
            let keep_redecl =
                ref_in_main(fe, main_inline_nominee, "void cl::keep()", "keep", RefRole::Redecl);
            let session = build_pair_session(
                fe,
                main_inline_nominee,
                &[main_moved],
                ("using namespace cl;", "cl"),
                &["legacy", "v1", "cl"],
                None,
            );
            assert_eq!(
                session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                SplitOpeningIndependence::Affected(vec![early_legacy]),
                "c{compat}, omitted-inline cl reopen"
            );
        });

        // Twin 3: moving the only `inline`-keyword opening of `v1` would drop
        // inline-ness on the retained reopen in `keep.h` -> Affected.
        multi_sources(&[("early.h", inline_drop_early), ("keep.h", inline_drop_keep)], BASE_MAIN)
            .check(compat, |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    BASE_MAIN,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Affected(vec![early_legacy]),
                    "c{compat}, inline consistency drop"
                );
            });
    }
}

#[test]
fn namespace_alias_independent_controls() {
    let unrelated_alias = "\
namespace aux { int z; }
namespace legacy { namespace a = aux; }
";
    let sys_header = "namespace legacy { namespace sys { int unrelated; } }\n";
    let main_via_alias = "\
#include \"early.h\"
#include \"keep.h\"
namespace legacy { struct Moved {}; }
namespace leg = legacy;
using namespace leg;
using namespace cl;
void cl::keep() {}
";

    for compat in ["19", "22"] {
        // Control 1: unrelated alias inside `legacy` -> Independent.
        multi_sources(&[("early.h", unrelated_alias), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    BASE_MAIN,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    Some("void cl::keep() {}"),
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Independent,
                    "c{compat}, unrelated alias"
                );
            },
        );

        // Control 2: `using namespace leg;` through alias `leg = legacy` with unrelated
        // `legacy::sys` unresolved -> Independent.
        multi_sources(&[("early.h", sys_header), ("keep.h", KEEP_HEADER)], main_via_alias).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_via_alias, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    main_via_alias,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Independent,
                    "c{compat}, via alias leg"
                );
            },
        );
    }
}

#[test]
fn namespace_alias_affected_twins() {
    let alias_named_cl = "\
namespace aux { int z; }
namespace legacy { inline namespace v1 { namespace cl = aux; } }
";
    let alias_to_cl = "namespace legacy { namespace sys { namespace a = cl; } }\n";
    let main_late_early = "\
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
#include \"early.h\"
";
    let main_after_keep_alias = "\
#include \"keep.h\"
#include \"early.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
";

    for compat in ["19", "22"] {
        // Twin 1: unresolved opening declaring `namespace cl = aux;` in inline `v1` -> Affected.
        multi_sources(&[("early.h", alias_named_cl), ("keep.h", KEEP_HEADER)], main_late_early)
            .check(compat, |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_late_early, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    main_late_early,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Affected(vec![early_legacy]),
                    "c{compat}, alias named cl"
                );
            });

        // Twin 2: unresolved opening declaring `namespace a = cl;` inside `legacy::sys` -> Affected.
        multi_sources(&[("early.h", alias_to_cl), ("keep.h", KEEP_HEADER)], main_after_keep_alias)
            .check(compat, |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl = ref_in_main(
                    fe,
                    main_after_keep_alias,
                    "void cl::keep()",
                    "keep",
                    RefRole::Redecl,
                );
                let session = build_pair_session(
                    fe,
                    main_after_keep_alias,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Affected(vec![early_legacy]),
                    "c{compat}, alias targeting cl"
                );
            });
    }
}

#[test]
fn namespace_alias_target_reopen_twin() {
    let keep_impl = "namespace legacy { namespace impl { void keep(); } }\n";
    let early_impl = "namespace legacy { namespace impl { int extra; } }\n";
    let main_alias_nominee = "\
#include \"early.h\"
#include \"keep.h\"
namespace legacy { struct Moved {}; }
namespace cl = legacy::impl;
using namespace legacy;
using namespace cl;
void cl::keep() {}
";

    for compat in ["19", "22"] {
        // Twin 3: unresolved opening reopens `legacy::impl`, the target of alias `cl` -> Affected.
        multi_sources(&[("early.h", early_impl), ("keep.h", keep_impl)], main_alias_nominee).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_alias_nominee, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    main_alias_nominee,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "impl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Affected(vec![early_legacy]),
                    "c{compat}, alias target reopened"
                );
            },
        );
    }
}

#[test]
fn transitive_using_directive_independent_controls() {
    let nested_unrelated_udir = "\
namespace ext_leaf { int z; }
namespace ext_mid { using namespace ext_leaf; }
namespace legacy { namespace sys { using namespace ext_mid; } }
";
    let rooted_unrelated_udir = "\
namespace ext_leaf { int z; }
namespace ext_mid { using namespace ext_leaf; }
namespace legacy { using namespace ::ext_mid; }
";

    for compat in ["19", "22"] {
        for (label, header) in [
            ("nested sys udir", nested_unrelated_udir),
            ("rooted external udir", rooted_unrelated_udir),
        ] {
            multi_sources(&[("early.h", header), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
                compat,
                |fe| {
                    let early_legacy = opening(fe, "early.h", "legacy");
                    let main_moved = opening(fe, "main.cpp", "legacy");
                    let keep_redecl =
                        ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                    let session = build_pair_session(
                        fe,
                        BASE_MAIN,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        None,
                    );
                    assert_eq!(
                        session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                        SplitOpeningIndependence::Independent,
                        "c{compat}, {label}"
                    );
                },
            );
        }
    }
}

#[test]
fn transitive_using_directive_affected_twins() {
    let transitive_to_cl = "\
namespace ext_mid { using namespace ::legacy::cl; }
namespace legacy { using namespace ::ext_mid; }
";
    let main_after_keep = "\
#include \"keep.h\"
#include \"early.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
";
    let bag_header = "namespace legacy { namespace bag { int y; } }\n";
    let main_relay = "\
#include \"early.h\"
#include \"keep.h\"
namespace relay { using namespace legacy::bag; }
namespace legacy { struct Moved {}; }
using namespace relay;
using namespace legacy;
using namespace cl;
void cl::keep() {}
";
    let inner_udir_cl = "namespace legacy { namespace sys { using namespace cl; } }\n";

    for compat in ["19", "22"] {
        // Twin 1: `using namespace ::ext_mid;` inside `u` reaches `::legacy::cl` transitively
        // -> Affected.
        multi_sources(&[("early.h", transitive_to_cl), ("keep.h", KEEP_HEADER)], main_after_keep)
            .check(compat, |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_after_keep, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    main_after_keep,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Affected(vec![early_legacy]),
                    "c{compat}, transitive to cl"
                );
            });

        // Twin 2: transitive relay `TU -> relay -> legacy::bag` depends on `u` as sole
        // opening of `legacy::bag` -> Affected.
        multi_sources(&[("early.h", bag_header), ("keep.h", KEEP_HEADER)], main_relay).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_relay, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    main_relay,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Affected(vec![early_legacy]),
                    "c{compat}, transitive relay sole provider"
                );
            },
        );

        // Twin 3: nested `using namespace cl;` inside `u` can nominate `mason::cl` when `u`
        // moves -> Affected.
        multi_sources(&[("early.h", inner_udir_cl), ("keep.h", KEEP_HEADER)], main_after_keep)
            .check(compat, |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_after_keep, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    main_after_keep,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Affected(vec![early_legacy]),
                    "c{compat}, nested using namespace cl"
                );
            });
    }
}

#[test]
fn later_opening_control_and_affected_twin() {
    let later_sys_main = "\
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
int main() { return 0; }
namespace legacy { namespace sys { int later_unrelated; } }
";
    let later_cl_main = "\
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
int main() { return 0; }
namespace legacy { namespace cl { int later_member; } }
";

    for compat in ["19", "22"] {
        // Control: later opening of `legacy::sys` -> Independent.
        multi_sources(&[("keep.h", KEEP_HEADER)], later_sys_main).check(compat, |fe| {
            let main_legacies = openings_in_file(fe, "main.cpp", "legacy");
            let [main_moved, later_legacy] = main_legacies.as_slice() else {
                panic!("expected 2 legacy openings in main.cpp: {main_legacies:?}");
            };
            let keep_redecl =
                ref_in_main(fe, later_sys_main, "void cl::keep()", "keep", RefRole::Redecl);
            for guard in [None, Some("void cl::keep() {}")] {
                let session = build_pair_session(
                    fe,
                    later_sys_main,
                    &[*main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    guard,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[*later_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Independent,
                    "c{compat}, later sys control, guard={guard:?}"
                );
            }
        });

        // Twin: later opening of `legacy::cl` after watched head and main() -> Affected.
        multi_sources(&[("keep.h", KEEP_HEADER)], later_cl_main).check(compat, |fe| {
            let main_legacies = openings_in_file(fe, "main.cpp", "legacy");
            let [main_moved, later_legacy] = main_legacies.as_slice() else {
                panic!("expected 2 legacy openings in main.cpp: {main_legacies:?}");
            };
            let later_cl = opening(fe, "main.cpp", "cl");
            let keep_redecl =
                ref_in_main(fe, later_cl_main, "void cl::keep()", "keep", RefRole::Redecl);
            for guard in [None, Some("void cl::keep() {}")] {
                let session = build_pair_session(
                    fe,
                    later_cl_main,
                    &[*main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    guard,
                );
                for u in [*later_legacy, later_cl] {
                    assert_eq!(
                        session.split_directive_pair_independence(&[u], &[keep_redecl]),
                        SplitOpeningIndependence::Affected(vec![u]),
                        "c{compat}, later cl twin, guard={guard:?}, u={u:?}"
                    );
                }
            }
        });
    }
}

#[test]
fn same_named_nested_namespace_elsewhere_is_independent() {
    let other_cl = "namespace other { namespace cl { int x; } }\n";
    let other_alias_cl = "namespace other { namespace a = legacy::cl; }\n";
    let main_after_keep = "\
#include \"keep.h\"
#include \"early.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
";

    for compat in ["19", "22"] {
        // Control: `namespace other { namespace cl { int x; } }` does not collide -> Independent.
        multi_sources(&[("early.h", other_cl), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
            compat,
            |fe| {
                let other_op = opening(fe, "early.h", "other");
                let other_cl_op = opening(fe, "early.h", "cl");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                for guard in [None, Some("void cl::keep() {}")] {
                    let session = build_pair_session(
                        fe,
                        BASE_MAIN,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        guard,
                    );
                    assert_eq!(
                        session.split_directive_pair_independence(
                            &[other_op, other_cl_op],
                            &[keep_redecl],
                        ),
                        SplitOpeningIndependence::Independent,
                        "c{compat}, other::cl control, guard={guard:?}"
                    );
                }
            },
        );

        // Contrast: `namespace other { namespace a = legacy::cl; }` targets `legacy::cl`
        // -> Affected.
        multi_sources(&[("early.h", other_alias_cl), ("keep.h", KEEP_HEADER)], main_after_keep)
            .check(compat, |fe| {
                let other_op = opening(fe, "early.h", "other");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_after_keep, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    main_after_keep,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[other_op], &[keep_redecl]),
                    SplitOpeningIndependence::Affected(vec![other_op]),
                    "c{compat}, other alias to legacy::cl"
                );
            });
    }
}

#[test]
fn sole_provider_and_multi_opening_filtering() {
    let sys_header = "namespace legacy { namespace sys { int unrelated; } }\n";
    let main_sole_provider = "\
#include \"early.h\"
using namespace legacy;
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace cl;
void cl::keep() {}
";
    let multi_header = "\
namespace legacy { namespace sys { int a; } }
namespace legacy { namespace cl { int b; } }
";

    for compat in ["19", "22"] {
        // Sole provider of `legacy` before `using namespace legacy;` -> Affected.
        multi_sources(&[("early.h", sys_header), ("keep.h", KEEP_HEADER)], main_sole_provider)
            .check(compat, |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_sole_provider, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    main_sole_provider,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Affected(vec![early_legacy]),
                    "c{compat}, sole provider before using namespace legacy"
                );
            });

        // Multi-opening filtering + deduplication: only the `cl` opening is returned.
        multi_sources(&[("early.h", multi_header), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
            compat,
            |fe| {
                let early_legacies = openings_in_file(fe, "early.h", "legacy");
                let [u_sys, u_cl] = early_legacies.as_slice() else {
                    panic!("expected 2 legacy openings in early.h: {early_legacies:?}");
                };
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    BASE_MAIN,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(
                        &[*u_sys, *u_cl, *u_cl],
                        &[keep_redecl],
                    ),
                    SplitOpeningIndependence::Affected(vec![*u_cl]),
                    "c{compat}, multi-opening filter"
                );
            },
        );
    }
}

#[test]
fn fail_closed_unknown_macro_openings() {
    let macro_outer = "\
#define OPEN_LEGACY namespace legacy
OPEN_LEGACY { namespace sys { int unrelated; } }
";
    let macro_inner = "\
#define OPEN_SYS namespace sys
namespace legacy { OPEN_SYS { int unrelated; } }
";
    let macro_plus_cl = "\
#define OPEN_LEGACY namespace legacy
OPEN_LEGACY { namespace sys { int a; } }
namespace legacy { namespace cl { int b; } }
";

    for compat in ["19", "22"] {
        // Macro-written unresolved opening -> Unknown.
        for (label, header) in [("macro outer", macro_outer), ("macro inner", macro_inner)] {
            multi_sources(&[("early.h", header), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
                compat,
                |fe| {
                    let early_legacy = openings_in_file(fe, "early.h", "legacy")[0];
                    let main_moved = opening(fe, "main.cpp", "legacy");
                    let keep_redecl =
                        ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                    let session = build_pair_session(
                        fe,
                        BASE_MAIN,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        None,
                    );
                    assert_eq!(
                        session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                        SplitOpeningIndependence::Unknown,
                        "c{compat}, {label}"
                    );
                },
            );
        }

        // Mixed [macro, affected] fails closed to Unknown (never masks Unknown behind Affected).
        multi_sources(&[("early.h", macro_plus_cl), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
            compat,
            |fe| {
                let early_legacies = openings_in_file(fe, "early.h", "legacy");
                let [u_macro, u_cl] = early_legacies.as_slice() else {
                    panic!("expected 2 legacy openings in early.h: {early_legacies:?}");
                };
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    BASE_MAIN,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[*u_macro, *u_cl], &[keep_redecl]),
                    SplitOpeningIndependence::Unknown,
                    "c{compat}, macro + affected"
                );
            },
        );
    }
}

#[test]
fn fail_closed_unknown_sessions_and_decls() {
    let sys_header = "namespace legacy { namespace sys { int unrelated; } }\n";

    for compat in ["19", "22"] {
        // Non-namespace DeclId and non-pair sessions -> Unknown.
        multi_sources(&[("early.h", sys_header), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                let pair_session = build_pair_session(
                    fe,
                    BASE_MAIN,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    pair_session.split_directive_pair_independence(&[fe.ast.tu], &[keep_redecl]),
                    SplitOpeningIndependence::Unknown,
                    "c{compat}, non-namespace decl"
                );

                // Plain `with_split_segments` (not `with_split_directive_pair`) -> Unknown.
                let new_root = fe.ast.symbols().intern("mason");
                let plain_split = RequalSession::with_split_segments(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[main_moved],
                    &[moved(main_moved)],
                    new_root,
                    &[],
                )
                .unwrap();
                assert_eq!(
                    plain_split.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Unknown,
                    "c{compat}, non-pair split session"
                );

                // Non-split session -> Unknown.
                let non_split = RequalSession::new(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                assert_eq!(
                    non_split.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Unknown,
                    "c{compat}, non-split session"
                );
            },
        );
    }
}

#[test]
fn fail_closed_unknown_macro_head_and_block_directive() {
    let sys_header = "namespace legacy { namespace sys { int unrelated; } }\n";
    let macro_head_main = "\
#include \"early.h\"
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
#define DEF_KEEP void cl::keep() {}
DEF_KEEP
";
    let block_udir_main = "\
#include \"early.h\"
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
void local_use() { using namespace legacy::cl; }
";

    for compat in ["19", "22"] {
        // Macro-written watched head lacks exact file evidence -> Unknown.
        multi_sources(&[("early.h", sys_header), ("keep.h", KEEP_HEADER)], macro_head_main).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let macro_keep = fe
                    .ast
                    .written_refs
                    .iter()
                    .find_map(|(id, row)| (row.role == RefRole::Redecl).then_some(id))
                    .expect("macro-written Redecl row");
                let session = build_pair_session(
                    fe,
                    macro_head_main,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[macro_keep]),
                    SplitOpeningIndependence::Unknown,
                    "c{compat}, macro-written watched head"
                );
            },
        );

        // Block-scope `using namespace legacy::cl;` breaks whole-unit emptiness evidence -> Unknown.
        multi_sources(&[("early.h", sys_header), ("keep.h", KEEP_HEADER)], block_udir_main).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, block_udir_main, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    block_udir_main,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Unknown,
                    "c{compat}, block-scope using namespace legacy::cl"
                );
            },
        );
    }
}

/// `[basic.lookup.unqual]`, `[namespace.memdef]/2`: an out-of-line function
/// whose semantic lookup-scope chain (`legacy::sys` -> `legacy`) depends on an
/// unresolved opening cannot be certified independent; moving the opening shifts
/// `cl::keep()` from `legacy::cl` to global `::cl` (confirmed with Clang).
#[test]
fn out_of_line_function_semantic_scope_depends_on_unresolved_opening() {
    let early = "namespace legacy { namespace sys { void g(); } }\n";
    let main_src = "\
#include \"keep.h\"
#include \"early.h\"
namespace cl { struct Other {}; }
namespace legacy { struct Moved {}; }
using namespace legacy::cl;
void legacy::sys::g() { cl::keep(); }
";
    let oracle_retained = "\
#include \"keep.h\"
#include \"early.h\"
namespace cl { struct Other {}; }
namespace mason { struct Moved {}; }
using namespace ::legacy::cl;
void legacy::cl::keep() {}
void legacy::sys::g() { cl::keep(); }
int main() { legacy::sys::g(); return 0; }
";
    let oracle_moved = "\
#include \"keep.h\"
namespace mason { namespace sys { void g(); } }
namespace cl { struct Other {}; }
namespace mason { struct Moved {}; }
using namespace ::legacy::cl;
void legacy::cl::keep() {}
void mason::sys::g() { cl::keep(); }
int main() { mason::sys::g(); return 0; }
";

    for compat in ["19", "22"] {
        let sources = multi_sources(&[("early.h", early), ("keep.h", KEEP_HEADER)], main_src);
        sources.check(compat, |fe| {
            let early_legacy = opening(fe, "early.h", "legacy");
            let early_sys = opening(fe, "early.h", "sys");
            let main_moved = opening(fe, "main.cpp", "legacy");
            let keep_val = ref_in_main(fe, main_src, "cl::keep();", "keep", RefRole::Expr);
            let cl_nns = ref_in_main(fe, main_src, "cl::keep();", "cl", RefRole::Nns);
            let session = build_pair_session(
                fe,
                main_src,
                &[main_moved],
                ("using namespace legacy::cl;", "cl"),
                &["legacy", "cl"],
                None,
            );
            for u in [early_legacy, early_sys] {
                assert_eq!(
                    session.split_directive_pair_independence(&[u], &[keep_val]),
                    SplitOpeningIndependence::Affected(vec![u]),
                    "c{compat}, ool fn value, u={u:?}"
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[u], &[cl_nns]),
                    SplitOpeningIndependence::Affected(vec![u]),
                    "c{compat}, ool fn nns, u={u:?}"
                );
            }
        });
        clang(&sources, compat, oracle_retained, None);
        clang(&sources, compat, oracle_moved, Some("no member named 'keep' in namespace 'cl'"));
    }
}

/// `[basic.lookup.unqual]`, `[class.mfct]/1`: out-of-line class member whose
/// enclosing class lives in an unresolved opening is `Affected` (confirmed with
/// Clang), and an out-of-line function whose declaration lives in an unresolved
/// opening even when another resolved opening of `legacy::sys` exists is also
/// `Affected`; a sibling unresolved opening (`other_sys`) stays `Independent`.
#[test]
fn out_of_line_class_member_and_resolved_scope_control() {
    let early_cls = "namespace legacy { namespace sys { struct S { void f(); }; } }\n";
    let main_cls = "\
#include \"keep.h\"
#include \"early.h\"
namespace cl { struct Other {}; }
namespace legacy { struct Moved {}; }
using namespace legacy::cl;
void legacy::sys::S::f() { cl::keep(); }
";
    let oracle_cls_retained = "\
#include \"keep.h\"
#include \"early.h\"
namespace cl { struct Other {}; }
namespace mason { struct Moved {}; }
using namespace ::legacy::cl;
void legacy::cl::keep() {}
void legacy::sys::S::f() { cl::keep(); }
int main() { legacy::sys::S s; s.f(); return 0; }
";
    let oracle_cls_moved = "\
#include \"keep.h\"
namespace mason { namespace sys { struct S { void f(); }; } }
namespace cl { struct Other {}; }
namespace mason { struct Moved {}; }
using namespace ::legacy::cl;
void legacy::cl::keep() {}
void mason::sys::S::f() { cl::keep(); }
int main() { mason::sys::S s; s.f(); return 0; }
";

    for compat in ["19", "22"] {
        let sources = multi_sources(&[("early.h", early_cls), ("keep.h", KEEP_HEADER)], main_cls);
        sources.check(compat, |fe| {
            let early_legacy = opening(fe, "early.h", "legacy");
            let early_sys = opening(fe, "early.h", "sys");
            let main_moved = opening(fe, "main.cpp", "legacy");
            let cl_nns = ref_in_main(fe, main_cls, "cl::keep();", "cl", RefRole::Nns);
            let session = build_pair_session(
                fe,
                main_cls,
                &[main_moved],
                ("using namespace legacy::cl;", "cl"),
                &["legacy", "cl"],
                None,
            );
            for u in [early_legacy, early_sys] {
                assert_eq!(
                    session.split_directive_pair_independence(&[u], &[cl_nns]),
                    SplitOpeningIndependence::Affected(vec![u]),
                    "c{compat}, ool class member, u={u:?}"
                );
            }
        });
        clang(&sources, compat, oracle_cls_retained, None);
        clang(&sources, compat, oracle_cls_moved, Some("no member named 'keep' in namespace 'cl'"));
    }
}

/// `[basic.lookup.unqual]`, `[namespace.memdef]/2`: out-of-line function whose
/// declaration lives in an unresolved opening is `Affected` even when another
/// resolved opening of `legacy::sys` exists; when the declaration lives in a
/// resolved header and only a sibling `other_sys` is unresolved, it certifies
/// `Independent`.
#[test]
fn out_of_line_resolved_sibling_control_and_shared_ns_decl_twin() {
    let resolved_other = "namespace legacy { namespace sys { int other_var; } }\n";
    let unresolved_decl = "namespace legacy { namespace sys { void g(); } }\n";
    let resolved_decl = "namespace legacy { namespace sys { void g(); } }\n";
    let unrelated_sibling = "namespace legacy { namespace other_sys { int unrelated; } }\n";
    let main_src = "\
#include \"keep.h\"
#include \"resolved_sys.h\"
#include \"early.h\"
namespace cl { struct Other {}; }
namespace legacy { struct Moved {}; }
using namespace legacy::cl;
void legacy::sys::g() { cl::keep(); }
";

    for compat in ["19", "22"] {
        // Shared-namespace twin: `resolved_sys.h` opens `legacy::sys`, but `g()` is
        // declared inside unresolved `early.h` -> Affected.
        multi_sources(
            &[
                ("resolved_sys.h", resolved_other),
                ("early.h", unresolved_decl),
                ("keep.h", KEEP_HEADER),
            ],
            main_src,
        )
        .check(compat, |fe| {
            let early_legacy = opening(fe, "early.h", "legacy");
            let early_sys = opening(fe, "early.h", "sys");
            let main_moved = opening(fe, "main.cpp", "legacy");
            let cl_nns = ref_in_main(fe, main_src, "cl::keep();", "cl", RefRole::Nns);
            let session = build_pair_session(
                fe,
                main_src,
                &[main_moved],
                ("using namespace legacy::cl;", "cl"),
                &["legacy", "cl"],
                None,
            );
            for u in [early_legacy, early_sys] {
                assert_eq!(
                    session.split_directive_pair_independence(&[u], &[cl_nns]),
                    SplitOpeningIndependence::Affected(vec![u]),
                    "c{compat}, shared-ns decl twin, u={u:?}"
                );
            }
        });

        // Control: `g()` is declared in resolved `resolved_sys.h`, while unresolved
        // `early.h` opens only unrelated sibling `legacy::other_sys` -> Independent.
        multi_sources(
            &[
                ("resolved_sys.h", resolved_decl),
                ("early.h", unrelated_sibling),
                ("keep.h", KEEP_HEADER),
            ],
            main_src,
        )
        .check(compat, |fe| {
            let early_legacy = opening(fe, "early.h", "legacy");
            let early_other = opening(fe, "early.h", "other_sys");
            let main_moved = opening(fe, "main.cpp", "legacy");
            let cl_nns = ref_in_main(fe, main_src, "cl::keep();", "cl", RefRole::Nns);
            let session = build_pair_session(
                fe,
                main_src,
                &[main_moved],
                ("using namespace legacy::cl;", "cl"),
                &["legacy", "cl"],
                None,
            );
            for u in [early_legacy, early_other] {
                assert_eq!(
                    session.split_directive_pair_independence(&[u], &[cl_nns]),
                    SplitOpeningIndependence::Independent,
                    "c{compat}, resolved-sys control, u={u:?}"
                );
            }
        });
    }
}

/// `[basic.link]/6`, `[dcl.meaning.general]/3.5`: block-scope `extern`
/// declarations bind in the innermost enclosing namespace, so an unresolved
/// opening containing `extern int probe;` affects a watched unqualified head
/// `&probe`, while an unrelated `extern` or non-`extern` local variable stays
/// `Independent`.
#[test]
fn block_scope_extern_affects_watched_head_and_controls() {
    let extern_probe = "namespace legacy { void helper() { extern int probe; (void)probe; } }\n";
    let extern_other =
        "namespace legacy { void helper() { extern int unrelated; (void)unrelated; } }\n";
    let local_probe = "namespace legacy { void helper() { int probe = 0; (void)probe; } }\n";
    let keep_with_probe = "\
namespace legacy {
  extern int probe;
  namespace cl { void keep(); }
}
";
    let main_src = "\
#include \"early.h\"
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
int *watched_probe = &probe;
";

    for compat in ["19", "22"] {
        // Affected twin: block-scope `extern int probe;` redeclares `legacy::probe`
        // inside unresolved `early.h` (moving `early.h` splits `probe` across sides).
        multi_sources(&[("early.h", extern_probe), ("keep.h", keep_with_probe)], main_src).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_src, "void cl::keep()", "keep", RefRole::Redecl);
                let probe_val = ref_in_main(fe, main_src, "&probe;", "probe", RefRole::Expr);
                let session = build_pair_session(
                    fe,
                    main_src,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                assert_eq!(
                    session.split_directive_pair_independence(
                        &[early_legacy],
                        &[keep_redecl, probe_val],
                    ),
                    SplitOpeningIndependence::Affected(vec![early_legacy]),
                    "c{compat}, block-scope extern probe"
                );
            },
        );

        // Controls: unrelated block-scope `extern` and non-`extern` local `probe`.
        for (label, early) in
            [("extern unrelated", extern_other), ("non-extern local probe", local_probe)]
        {
            multi_sources(&[("early.h", early), ("keep.h", keep_with_probe)], main_src).check(
                compat,
                |fe| {
                    let early_legacy = opening(fe, "early.h", "legacy");
                    let main_moved = opening(fe, "main.cpp", "legacy");
                    let keep_redecl =
                        ref_in_main(fe, main_src, "void cl::keep()", "keep", RefRole::Redecl);
                    let probe_val = ref_in_main(fe, main_src, "&probe;", "probe", RefRole::Expr);
                    let session = build_pair_session(
                        fe,
                        main_src,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        None,
                    );
                    assert_eq!(
                        session.split_directive_pair_independence(
                            &[early_legacy],
                            &[keep_redecl, probe_val],
                        ),
                        SplitOpeningIndependence::Independent,
                        "c{compat}, {label}"
                    );
                },
            );
        }
    }
}

/// `[namespace.unnamed]`: unnamed namespaces are transparent into their
/// enclosing namespace; an unresolved opening containing `namespace { namespace
/// cl { ... } }` (even after the watched head) is `Affected`, while an
/// unrelated unnamed namespace stays `Independent`.
#[test]
fn unnamed_namespace_controls_and_affected_twin() {
    let unrelated_anon = "namespace legacy { namespace { int unrelated; } }\n";
    let colliding_anon = "namespace legacy { namespace { namespace cl { int colliding; } } }\n";
    let main_late_anon = "\
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
#include \"early.h\"
";

    for compat in ["19", "22"] {
        // Control: unnamed namespace carrying only `unrelated` -> Independent.
        multi_sources(&[("early.h", unrelated_anon), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
            compat,
            |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                for guard in [None, Some("void cl::keep() {}")] {
                    let session = build_pair_session(
                        fe,
                        BASE_MAIN,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        guard,
                    );
                    assert_eq!(
                        session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                        SplitOpeningIndependence::Independent,
                        "c{compat}, unnamed control, guard={guard:?}"
                    );
                }
            },
        );

        // Twin: unnamed namespace carrying `namespace cl` after watched head -> Affected.
        multi_sources(&[("early.h", colliding_anon), ("keep.h", KEEP_HEADER)], main_late_anon)
            .check(compat, |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, main_late_anon, "void cl::keep()", "keep", RefRole::Redecl);
                for guard in [None, Some("void cl::keep() {}")] {
                    let session = build_pair_session(
                        fe,
                        main_late_anon,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        guard,
                    );
                    assert_eq!(
                        session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                        SplitOpeningIndependence::Affected(vec![early_legacy]),
                        "c{compat}, unnamed cl twin, guard={guard:?}"
                    );
                }
            });
    }
}

/// `[namespace.def.inline]`: GNU `abi_tag` preservation on touched inline
/// namespaces — matching tags on every opening certify `Independent`, omitting
/// the canonical tag on a retained reopen reports `Affected`, and conflicting
/// tags fail closed with `Unknown`.
#[test]
fn inline_namespace_abi_tag_preservation_and_conflicts() {
    let tagged_early = "namespace legacy { inline namespace __attribute__((abi_tag(\"cxx11\"))) v1 \
                        { namespace sys { int a; } } }\n";
    let tagged_keep = "\
namespace legacy {
  inline namespace __attribute__((abi_tag(\"cxx11\"))) v1 { int b; }
  namespace cl { void keep(); }
}
";
    let untagged_keep = "\
namespace legacy {
  inline namespace v1 { int b; }
  namespace cl { void keep(); }
}
";
    let conflict_tu_early = "\
inline namespace __attribute__((abi_tag(\"a\"))) v_tu { int a; }
inline namespace __attribute__((abi_tag(\"b\"))) v_tu { int b; }
namespace legacy { namespace sys { int unrelated; } }
";

    for compat in ["19", "22"] {
        for (label, early, keep, expected) in [
            ("matching abi_tag", tagged_early, tagged_keep, SplitOpeningIndependence::Independent),
            (
                "dropped abi_tag",
                tagged_early,
                untagged_keep,
                SplitOpeningIndependence::Affected(Vec::new()),
            ),
            (
                "conflicting abi_tag",
                conflict_tu_early,
                KEEP_HEADER,
                SplitOpeningIndependence::Unknown,
            ),
        ] {
            multi_sources(&[("early.h", early), ("keep.h", keep)], BASE_MAIN).check(compat, |fe| {
                let early_legacy = opening(fe, "early.h", "legacy");
                let main_moved = opening(fe, "main.cpp", "legacy");
                let keep_redecl =
                    ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                let session = build_pair_session(
                    fe,
                    BASE_MAIN,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    None,
                );
                let want = match expected {
                    SplitOpeningIndependence::Affected(_) => {
                        SplitOpeningIndependence::Affected(vec![early_legacy])
                    }
                    other => other,
                };
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    want,
                    "c{compat}, {label}"
                );
            });
        }
    }
}

fn with_restored_pch(
    dir: &Path,
    header: &str,
    consumer: &str,
    compat: &str,
    check: impl FnOnce(&Ast, &SourceManager, &PpRecord, FileId),
) {
    let hdr_path = dir.join("keep.h");
    let pch_path = dir.join("keep.pch");
    let main_path = dir.join("main.cpp");
    std::fs::write(&hdr_path, header).unwrap();
    std::fs::write(&main_path, consumer).unwrap();
    let pch_args = vec![
        "-std=c++20".to_owned(),
        format!("-fclang-compat={compat}"),
        "-fkiln-written-refs".to_owned(),
        "-fkiln-decl-extents".to_owned(),
        "-fkiln-pp-record".to_owned(),
        "-fkiln-pch-snapshot".to_owned(),
        "-x".to_owned(),
        "c++-header".to_owned(),
        hdr_path.to_str().unwrap().to_owned(),
        "-o".to_owned(),
        pch_path.to_str().unwrap().to_owned(),
    ];
    let code = kiln_driver::run_as(
        "kiln++",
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
    assert!(sm.has_snapshot_prefix(), "compat {compat}: expected snapshot prefix");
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
    popts.clang_compat = compat.parse::<u32>().unwrap();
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
    assert_eq!(pp.snap_restore_record(&mut reader).expect("PpRecord"), RecordCarry::Restored);
    assert_eq!(reader.remaining(), 0, "compat {compat}: trailing snapshot bytes");
    sema.ast.written_refs.begin_ns_layout();
    let main_id = sm.load_file(&main_path).expect("main file");
    assert!(!sm.is_virtual(main_id), "compat {compat}: consumer must be file-backed");
    pp.enter_next_main_file(main_id).expect("enter main file");
    pp.record_directive_sites();
    let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
    assert_eq!(engine.error_count(), 0, "compat {compat}: consumer parse errors");
    check(&tu.ast, &sm, pp.record().expect("pp record"), main_id);
}

/// `[cpp.pre]`: a restored precompiled-header snapshot prefix fails closed with
/// `Unknown` in both the unguarded and guarded alternatives.
#[test]
fn pch_snapshot_prefix_returns_unknown() {
    let consumer = "\
namespace legacy { namespace sys { int unrelated; } }
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
";
    for compat in ["19", "22"] {
        let sources = Sources::new("", consumer);
        with_restored_pch(&sources.0, KEEP_HEADER, consumer, compat, |ast, sm, pp, main_file| {
            let loc = |spelling: &str, token: &str| {
                let off = consumer.rfind(spelling).unwrap() + spelling.find(token).unwrap();
                sm.loc(main_file, u32::try_from(off).unwrap())
            };
            let ref_at = |spelling, token, role| {
                let at = loc(spelling, token);
                ast.written_refs
                    .iter()
                    .find_map(|(id, row)| (row.range.lo == at && row.role == role).then_some(id))
                    .unwrap()
            };
            let main_legacies: Vec<_> = ast
                .namespace_defs()
                .filter(|n| {
                    sm.offset_of(n.namespace_kw).is_some_and(|(f, _)| f == main_file)
                        && ast
                            .decls
                            .get(n.decl)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "legacy")
                })
                .map(|n| n.decl)
                .collect();
            let [unresolved, moved_op] = main_legacies.as_slice() else {
                panic!("expected 2 legacy openings in main.cpp: {main_legacies:?}");
            };
            let ret_dir = ast
                .written_refs
                .get(ref_at("using namespace cl;", "cl", RefRole::UsingDirective))
                .enclosing
                .unwrap();
            let keep_redecl = ref_at("void cl::keep()", "keep", RefRole::Redecl);
            let sym = |s| ast.symbols().intern(s);
            let root = [sym("mason")];
            let retained = [sym("legacy"), sym("cl")];
            let guard_target = [sym("mason"), sym("cl")];
            let added = [AddedUsingDirective {
                at: loc("using namespace cl;", ""),
                written: &root,
                rooted: true,
                target: &root,
                at_boundary: None,
            }];
            for guard in [None, Some("void cl::keep() {}")] {
                let session = RequalSession::with_split_directive_pair(
                    ast,
                    sm,
                    pp,
                    (&[*moved_op], &[moved(*moved_op)]),
                    root[0],
                    &added,
                    SplitDirectivePair {
                        retained_directive: ret_dir,
                        retained: &retained,
                        guard: guard.map(|before| SplitGuardedImport {
                            at: loc(before, ""),
                            target: &guard_target,
                            id: GUARD_ID,
                        }),
                    },
                )
                .unwrap();
                assert_eq!(
                    session.split_directive_pair_independence(&[*unresolved], &[keep_redecl]),
                    SplitOpeningIndependence::Unknown,
                    "c{compat}, pch snapshot, guard={guard:?}"
                );
            }
        });
    }
}

/// `[module.import]`: an imported C++20 module fails closed with `Unknown` in
/// both the unguarded and guarded alternatives.
#[test]
fn imported_module_returns_unknown() {
    let sys_header = "namespace legacy { namespace sys { int unrelated; } }\n";
    let source = format!("import prefix;\n{BASE_MAIN}");
    let compiler = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    for compat in ["19", "22"] {
        let sources = multi_sources(&[("early.h", sys_header), ("keep.h", KEEP_HEADER)], &source);
        std::fs::write(sources.0.join("prefix.cppm"), "export module prefix;\n").unwrap();
        let output = Command::new(&compiler)
            .current_dir(&sources.0)
            .args(["-std=c++20", &format!("-fclang-compat={compat}")])
            .args(["--precompile", "prefix.cppm", "-o", "prefix.pcm"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let module = format!("-fmodule-file=prefix={}", sources.0.join("prefix.pcm").display());
        sources.check_with_args(compat, &["-std=c++20", &module], |fe| {
            let early_legacy = opening(fe, "early.h", "legacy");
            let main_moved = opening(fe, "main.cpp", "legacy");
            let keep_redecl = ref_in_main(fe, &source, "void cl::keep()", "keep", RefRole::Redecl);
            for guard in [None, Some("void cl::keep() {}")] {
                let session = build_pair_session(
                    fe,
                    &source,
                    &[main_moved],
                    ("using namespace cl;", "cl"),
                    &["legacy", "cl"],
                    guard,
                );
                assert_eq!(
                    session.split_directive_pair_independence(&[early_legacy], &[keep_redecl]),
                    SplitOpeningIndependence::Unknown,
                    "c{compat}, imported module, guard={guard:?}"
                );
            }
        });
    }
}

/// `[dcl.link]`, `[module.interface]`: unresolved openings enclosed in
/// `extern "C"` or `export` fail closed with `Unknown`.
#[test]
fn extern_c_and_export_openings_return_unknown() {
    let extern_c_other = "extern \"C\" { namespace other { int x; } }\n";
    let extern_c_nested = "namespace legacy { extern \"C\" { namespace sys { int x; } } }\n";
    let export_main = "\
export module demo;
namespace legacy { namespace cl { void keep(); } }
export namespace other { int x; }
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
";

    for compat in ["19", "22"] {
        // `extern "C"` around an unresolved opening (outer or nested) -> Unknown.
        for (label, early, name) in [
            ("extern C other", extern_c_other, "other"),
            ("extern C nested sys", extern_c_nested, "legacy"),
        ] {
            multi_sources(&[("early.h", early), ("keep.h", KEEP_HEADER)], BASE_MAIN).check(
                compat,
                |fe| {
                    let u = opening(fe, "early.h", name);
                    let main_moved = opening(fe, "main.cpp", "legacy");
                    let keep_redecl =
                        ref_in_main(fe, BASE_MAIN, "void cl::keep()", "keep", RefRole::Redecl);
                    let session = build_pair_session(
                        fe,
                        BASE_MAIN,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        None,
                    );
                    assert_eq!(
                        session.split_directive_pair_independence(&[u], &[keep_redecl]),
                        SplitOpeningIndependence::Unknown,
                        "c{compat}, {label}"
                    );
                },
            );
        }

        // `export namespace` in a C++20 module interface unit -> Unknown.
        Sources::new("", export_main).check(compat, |fe| {
            let exported = opening(fe, "main.cpp", "other");
            let main_legacies = openings_in_file(fe, "main.cpp", "legacy");
            let [_, main_moved] = main_legacies.as_slice() else {
                panic!("expected 2 legacy openings in export_main: {main_legacies:?}");
            };
            let keep_redecl =
                ref_in_main(fe, export_main, "void cl::keep()", "keep", RefRole::Redecl);
            let session = build_pair_session(
                fe,
                export_main,
                &[*main_moved],
                ("using namespace cl;", "cl"),
                &["legacy", "cl"],
                None,
            );
            assert_eq!(
                session.split_directive_pair_independence(&[exported], &[keep_redecl]),
                SplitOpeningIndependence::Unknown,
                "c{compat}, export namespace"
            );
        });
    }
}

/// `[namespace.def]`: an unclosed namespace opening at EOF (`rbrace == None`)
/// fails closed with `Unknown`.
#[test]
fn unclosed_opening_returns_unknown() {
    let unclosed_main = "\
#include \"keep.h\"
namespace legacy { struct Moved {}; }
using namespace legacy;
using namespace cl;
void cl::keep() {}
namespace other { int unclosed;
";

    for compat in ["19", "22"] {
        let sources = multi_sources(&[("keep.h", KEEP_HEADER)], unclosed_main);
        let path = sources.0.join("main.cpp");
        let args = vec![
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            format!("-fclang-compat={compat}"),
            path.to_string_lossy().into_owned(),
        ];
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.decl_extents = true;
        opts.pp_record = true;
        opts.record_lookups = true;
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let unclosed = opening(fe, "main.cpp", "other");
            assert!(fe.ast.namespace_def(unclosed).unwrap().rbrace.is_none());
            let main_moved = opening(fe, "main.cpp", "legacy");
            let keep_redecl =
                ref_in_main(fe, unclosed_main, "void cl::keep()", "keep", RefRole::Redecl);
            let session = build_pair_session(
                fe,
                unclosed_main,
                &[main_moved],
                ("using namespace cl;", "cl"),
                &["legacy", "cl"],
                None,
            );
            assert_eq!(
                session.split_directive_pair_independence(&[unclosed], &[keep_redecl]),
                SplitOpeningIndependence::Unknown,
                "c{compat}, unclosed namespace"
            );
        })
        .unwrap();
        assert!(report.errors > 0, "c{compat}: expected parse error for unclosed namespace");
    }
}

/// A new root that the unit opens already is outside the proof (WP-6068):
/// `Unknown`, where the same unit without that opening is `Independent`.
#[test]
fn a_new_root_that_is_open_already_is_unknown() {
    let header = "namespace legacy { namespace sys { int unrelated; } }\n";
    for compat in ["19", "22"] {
        for (open, expected) in [
            ("", SplitOpeningIndependence::Independent),
            ("namespace other { }\n", SplitOpeningIndependence::Independent),
            ("namespace mason { }\n", SplitOpeningIndependence::Unknown),
        ] {
            let source = format!("{open}{BASE_MAIN}");
            multi_sources(&[("early.h", header), ("keep.h", KEEP_HEADER)], &source).check(
                compat,
                |fe| {
                    let early = opening(fe, "early.h", "legacy");
                    let main_moved = opening(fe, "main.cpp", "legacy");
                    let keep = ref_in_main(fe, &source, "void cl::keep()", "keep", RefRole::Redecl);
                    let session = build_pair_session(
                        fe,
                        &source,
                        &[main_moved],
                        ("using namespace cl;", "cl"),
                        &["legacy", "cl"],
                        None,
                    );
                    let answer = session.split_directive_pair_independence(&[early], &[keep]);
                    assert_eq!(answer, expected, "c{compat} {open:?}");
                },
            );
        }
    }
}
