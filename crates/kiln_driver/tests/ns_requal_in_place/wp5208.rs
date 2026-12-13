//! [basic.lookup.unqual], [namespace.udir]: a block-scope nomination
//! can affect unqualified lookup through its whole namespace closure.

use kiln_driver::{AddedUsingDirective, OpeningWrapSegment, SplitSide, respell_admissible};
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

const POINT: &str = "Point p(T);";
const KEEP: &str = "inline long keep";
const LATER: &str = "inline long later";
const MAIN: &str = r#"#include "lookup.h"
int main() {
    legacy::sys::Point q(2);
    return !(q.value == 9 && legacy::sys::keep(1) == EXPECTED);
}
"#;

fn header(extra: &str, scope: &str, before: &str, after: &str, suffix: &str) -> String {
    format!(
        r#"namespace other {{ struct seconds {{ long value; explicit seconds(long n) : value(n + 3) {{}} }}; }}
{extra}
namespace legacy {{
namespace sys {{ struct Point {{ long value; explicit Point(long n) : value(n + 7) {{}} }}; }}
CUT
namespace sys {{
{scope}
{KEEP}(long T) {{
    {before}
    {POINT}
    {after}
    return p.value + seconds(T).value;
}}
{LATER}() {{ return 0; }}
}}
}}
{suffix}
"#
    )
}

fn in_both_splits(
    header: &str,
    added_before: Option<&str>,
    check: impl Fn(&FrontEnd<'_, '_>, &RequalSession<'_, '_>, WrittenRefId, &str, &str) + Sync,
) {
    let original = MAIN.replace("EXPECTED", "12");
    for whole in [true, false] {
        let source = header.replace("CUT", if whole { "}\nnamespace legacy {" } else { "" });
        let mut projected = header.replace("CUT", "}\nnamespace legacy {").replacen(
            "namespace legacy {",
            "namespace acme {",
            1,
        );
        if let Some(before) = added_before {
            projected = projected.replacen(before, &format!("using namespace decoy;\n{before}"), 1);
        }
        let sources = Sources::new(&source, &original);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let root = opening(fe, "lookup.h", "legacy");
                let extent = ast.namespace_def(root).unwrap();
                let (file, _) = fe.sm.offset_of(extent.namespace_kw).unwrap();
                let at = |text| fe.sm.loc(file, u32::try_from(source.find(text).unwrap()).unwrap());
                let cut = at("namespace sys {\n");
                let sym = |name| ast.symbols().intern(name);
                let target = ["legacy", "sys", "decoy"].map(sym);
                let added = added_before.map(|before| AddedUsingDirective {
                    at: at(before),
                    written: &target[2..],
                    rooted: false,
                    target: &target,
                    at_boundary: None,
                });
                let added = added.as_slice();
                let pp = fe.pp.record().unwrap();
                let session = if whole {
                    RequalSession::with_retained_openings(
                        ast,
                        fe.sm,
                        pp,
                        &[root],
                        sym("acme"),
                        added,
                    )
                    .unwrap()
                } else {
                    RequalSession::with_split_segments(
                        ast,
                        fe.sm,
                        pp,
                        &[root],
                        &[
                            OpeningWrapSegment {
                                opening: root,
                                start: None,
                                end: Some(cut),
                                side: SplitSide::Moved,
                            },
                            OpeningWrapSegment {
                                opening: root,
                                start: Some(cut),
                                end: None,
                                side: SplitSide::Retained,
                            },
                        ],
                        sym("acme"),
                        added,
                    )
                    .unwrap()
                };
                let point = at(POINT);
                let row = ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Type && r.range.lo == point).then_some(id)
                    })
                    .expect("missing written Point type");
                check(fe, &session, row, compat, &projected);
            });
        }
    }
}

fn written(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
) -> Result<Vec<Symbol>, RequalReason> {
    respell_admissible(session, row, 0, NsRef::Real(fe.ast.tu), false)
}

fn qualify(
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    rooted: bool,
) -> Result<Vec<Symbol>, RequalReason> {
    respell_admissible(session, row, 0, session.projected_ref_owner(row).unwrap(), rooted)
}

fn run_edited(compat: &str, header: &str, prefix: &str, value: &str, error: Option<&str>) {
    let header = header.replacen(POINT, &format!("{prefix}{POINT}"), 1);
    let main = MAIN.replace("legacy::sys::Point", "acme::sys::Point").replace("EXPECTED", value);
    let sources = Sources::new(&header, &main);
    clang(&sources, compat, &main, error);
}

fn certified_forms(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    compat: &str,
    header: &str,
) {
    assert_eq!(written(fe, session, row), Err(RequalReason::QualifierUnstable));
    for rooted in [false, true] {
        let symbols = fe.ast.symbols();
        let path = qualify(session, row, rooted).unwrap();
        assert_eq!(path, ["acme", "sys"].map(|name| symbols.intern(name)));
        let mut prefix = if rooted { "::".to_owned() } else { String::new() };
        for part in path {
            prefix.push_str(symbols.as_str(part));
            prefix.push_str("::");
        }
        run_edited(compat, header, &prefix, "12", None);
    }
}

const OTHER: &str = "using namespace other;";
const DECOY: &str = "struct Point { long value; explicit Point(long n) : value(n + 70) {} };";

#[test]
fn an_unrelated_nominee_does_not_block_an_edit() {
    let later_candidate = format!("namespace other {{ {DECOY} }}");
    let early_directive = format!("using namespace ::earlier; {OTHER}");
    for source in [
        header("", "", OTHER, "", ""),
        header("namespace earlier {}", "", &early_directive, "", ""),
        header("", OTHER, "", "", ""),
        header("", "", OTHER, "", &later_candidate),
        header(&later_candidate, "", "", OTHER, ""),
    ] {
        in_both_splits(&source, None, certified_forms);
    }
}

#[test]
fn a_same_name_candidate_in_the_nomination_closure_blocks_the_unqualified_lookup() {
    for extra in [
        format!("namespace other {{ {DECOY} }}"),
        format!("namespace inner {{ {DECOY} }} namespace other {{ using namespace inner; }}"),
        format!("namespace other {{ inline namespace v1 {{ {DECOY} }} }}"),
    ] {
        let source = header(&extra, "", OTHER, "", "");
        in_both_splits(&source, None, |fe, session, row, compat, projected| {
            assert_eq!(written(fe, session, row), Err(RequalReason::NoEvidence));
            run_edited(compat, projected, "", "75", None);
            run_edited(compat, projected, "::acme::sys::", "12", None);
        });
    }
}

#[test]
fn a_local_nomination_can_block_a_proposed_namespace_prefix() {
    let source =
        header("namespace other { namespace acme { namespace sys {} } }", "", OTHER, "", "");
    in_both_splits(&source, None, |fe, session, row, compat, projected| {
        assert_eq!(qualify(session, row, false), Err(RequalReason::NoEvidence));
        let symbols = fe.ast.symbols();
        assert_eq!(
            qualify(session, row, true),
            Ok(["acme", "sys"].map(|s| symbols.intern(s)).to_vec())
        );
        run_edited(
            compat,
            projected,
            "acme::sys::",
            "12",
            Some("reference to 'acme' is ambiguous"),
        );
        run_edited(compat, projected, "::acme::sys::", "12", None);
    });
}

#[test]
fn a_nomination_is_replayed_before_the_use_and_at_its_own_site() {
    let scope = "namespace decoy::other { struct seconds { long value; explicit seconds(long n) : value(n + 30) {} }; }";
    let source = header("", scope, OTHER, "", "");
    in_both_splits(&source, Some(KEEP), |fe, session, row, compat, projected| {
        assert_eq!(written(fe, session, row), Err(RequalReason::NoEvidence));
        run_edited(compat, projected, "::acme::sys::", "39", None);
    });
    in_both_splits(&source, Some(LATER), certified_forms);
}

#[test]
fn divided_nominees_and_unproven_local_prefixes_stay_unanswerable() {
    for before in [
        "using namespace ::other; using namespace ::legacy::sys;",
        "namespace local = ::other; using namespace local;",
    ] {
        let source = header("", "", before, "", "");
        in_both_splits(&source, None, |fe, session, row, compat, projected| {
            assert_eq!(written(fe, session, row), Err(RequalReason::NoEvidence));
            run_edited(compat, projected, "::acme::sys::", "12", None);
        });
    }
}

#[test]
fn a_renamed_nominee_stays_unanswerable() {
    let source =
        header("", "", "using namespace ::other; using namespace ::legacy::sys::route;", "", "")
            .replacen(
                "namespace sys { struct Point",
                "namespace sys { namespace route {} struct Point",
                1,
            );
    in_both_splits(&source, None, |fe, session, row, compat, projected| {
        assert_eq!(written(fe, session, row), Err(RequalReason::NoEvidence));
        let corrected = projected.replace("::legacy::sys::route", "::acme::sys::route");
        run_edited(compat, &corrected, "::acme::sys::", "12", None);
    });
}
