//! Unresolved-opening independence proofs for guarded using-directive pairs
//! (`[namespace.def.inline]`, `[namespace.alias]`, `[namespace.udir]`; WP-5254).

use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitDirectivePair, SplitGuardedImport,
    SplitOpeningIndependence, SplitSide,
};
use kiln_source::Loc;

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
