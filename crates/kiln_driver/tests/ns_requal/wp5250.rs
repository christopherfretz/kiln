//! As-written certification for dependent unqualified calls and dependent
//! operator expressions (`spec/ast.md` §4.3.1, WP-5250; `[temp.res.general]/1`,
//! `[temp.dep.candidate]/1`, `[basic.lookup.argdep]/1-4`,
//! `[over.match.oper]/3-4`, `[over.match.best]`, `[temp.names]/3`,
//! `[namespace.udir]/2`, `[temp.point]`, `[basic.scope.scope]/4`,
//! `[expr.prim.req]`).

use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef, SplitSide};
use kiln_ast::written_refs::{
    CoverageGap, REF_DEPENDENT, RefRole, SPEC_BUILTIN, SUBST_DEPENDENT, Uncovered, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    AdlScope, DependentRespellRefusal, DependentRespellSpelling, DependentRow,
    DependentSiteRefusal, NoEvidenceReason, OpeningWrapSegment, RequalSession, TemplateIdObserver,
    TemplateIdParseRefusal, dependent_site_admissible, dependent_site_respell_admissible,
    rename_rule_plan,
};
use kiln_source::Loc;

use super::{Scratch, ns};

use DependentSiteRefusal as R;
use NoEvidenceReason as N;

fn dep_options(keys: bool) -> FrontEndOptions {
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = keys;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.record_lookups = true;
    opts
}

fn parse_dep<T: Send>(
    compat: u8,
    std_flag: &str,
    keys: bool,
    extra_args: &[&str],
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let scratch = Scratch::new();
    let path = scratch.write(&format!("wp5250_c{compat}.cpp"), src);
    let mut args =
        vec![std_flag.to_owned(), "-fsyntax-only".to_owned(), format!("-fclang-compat={compat}")];
    for &arg in extra_args {
        args.push(arg.to_owned());
    }
    args.push(path.to_string_lossy().into_owned());
    let report = run_front_end("kiln++", &args, dep_options(keys), |fe| check(fe)).unwrap();
    assert_eq!(report.errors, 0, "compat={compat} {std_flag}: {:?}\n{src}", report.first_error);
    report.value.expect("no translation unit")
}

fn loc_in(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, prefix: &str) -> Loc {
    let offset = u32::try_from(
        src.find(needle).unwrap_or_else(|| panic!("missing needle {needle:?}")) + prefix.len(),
    )
    .unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn loc_in_nth(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, nth: usize, prefix: &str) -> Loc {
    let base = src
        .match_indices(needle)
        .nth(nth)
        .map_or_else(|| panic!("missing occurrence {nth} of {needle:?}"), |(i, _)| i);
    let offset = u32::try_from(base + prefix.len()).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn ref_at(fe: &FrontEnd<'_, '_>, loc: Loc, role: RefRole) -> WrittenRefId {
    let target_off = fe.sm.offset_of(loc);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            if r.role != role {
                return None;
            }
            let lo = fe.sm.expansion_loc(r.range.lo);
            (fe.sm.offset_of(lo) == target_off).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing {role:?} written ref at {target_off:?}"))
}

fn dep_ref_at(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    needle: &str,
    prefix: &str,
    role: RefRole,
) -> WrittenRefId {
    let target = loc_in(fe, src, needle, prefix);
    let target_off = fe.sm.offset_of(target);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            if r.role != role || r.flags & REF_DEPENDENT == 0 {
                return None;
            }
            let lo = fe.sm.expansion_loc(r.range.lo);
            (fe.sm.offset_of(lo) == target_off).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing dependent {role:?} ref for {needle:?}"))
}

fn dep_ref_at_nth(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    needle: &str,
    nth: usize,
    prefix: &str,
    role: RefRole,
) -> WrittenRefId {
    let target = loc_in_nth(fe, src, needle, nth, prefix);
    let target_off = fe.sm.offset_of(target);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            if r.role != role || r.flags & REF_DEPENDENT == 0 {
                return None;
            }
            let lo = fe.sm.expansion_loc(r.range.lo);
            (fe.sm.offset_of(lo) == target_off).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing dependent {role:?} ref #{nth} for {needle:?}"))
}

fn openings_named(fe: &FrontEnd<'_, '_>, name: &str) -> Vec<DeclId> {
    let main = fe.main_file.unwrap();
    fe.ast
        .namespace_defs()
        .filter(|n| {
            fe.sm.offset_of(n.namespace_kw).is_some_and(|(f, _)| f == main)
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

fn split_openings<'a>(
    fe: &'a FrontEnd<'a, '_>,
    moved_openings: &[DeclId],
    new_root: &str,
) -> RequalSession<'a, 'static> {
    let sym = fe.ast.symbols().intern(new_root);
    RequalSession::with_retained_openings(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        moved_openings,
        sym,
        &[],
    )
    .unwrap()
}

fn cut_two<'a>(
    fe: &'a FrontEnd<'a, '_>,
    src: &str,
    opening: DeclId,
    cut_needle: &str,
    first_side: SplitSide,
    second_side: SplitSide,
    new_root: &str,
) -> RequalSession<'a, 'static> {
    let cut = loc_in(fe, src, cut_needle, "");
    let segments = [
        OpeningWrapSegment { opening, start: None, end: Some(cut), side: first_side },
        OpeningWrapSegment { opening, start: Some(cut), end: None, side: second_side },
    ];
    let sym = fe.ast.symbols().intern(new_root);
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[opening],
        &segments,
        sym,
        &[],
    )
    .unwrap()
}

fn clang_run(compat: u8, std_flag: &str, label: &str, program: &str) -> Option<i32> {
    let scratch = Scratch::new();
    let path = scratch.write(&format!("{label}_c{compat}.cpp"), program);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let out = match Command::new(&compiler).args([std_flag, "-o"]).arg(&exe).arg(&path).output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    assert!(
        out.status.success(),
        "{compiler} {std_flag} {label} failed:\n{}\n{program}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(Command::new(&exe).status().unwrap().code().unwrap_or(-1))
}

fn clang_must_reject(compat: u8, std_flag: &str, extra: &[&str], label: &str, program: &str) {
    let scratch = Scratch::new();
    let path = scratch.write(&format!("{label}_c{compat}_reject.cpp"), program);
    let compiler = format!("clang++-{compat}");
    let out = match Command::new(&compiler)
        .arg(std_flag)
        .args(extra)
        .arg("-fsyntax-only")
        .arg(&path)
        .output()
    {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    assert!(
        !out.status.success(),
        "{compiler} {std_flag} {label} unexpectedly compiled:\n{program}"
    );
}

fn assert_clang_matches(compat: u8, std_flag: &str, label: &str, orig: &str, edited: &str) {
    if let (Some(a), Some(b)) = (
        clang_run(compat, std_flag, &format!("{label}_orig"), orig),
        clang_run(compat, std_flag, &format!("{label}_edit"), edited),
    ) {
        assert_eq!(a, b, "clang++-{compat} {std_flag} {label}: exit code changed {a} -> {b}");
    }
}

/// Summary of the rows recorded for a site's selection group, used by the
/// edited-unit property check to verify that Kiln produces the same selections
/// and failures after the edit.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RowSummary {
    is_spec: bool,
    is_builtin: bool,
    is_failure: bool,
    selected_name: Option<String>,
}

fn decl_unqualified_name(ast: &Ast, d: DeclId) -> String {
    let first = ast.first(ast.strip_shadow(d));
    let key = if let Some((_, spec)) = ast.spec_info(first) {
        ast.first(spec.template)
    } else {
        ast.described_template(first).map_or(first, |t| ast.first(t))
    };
    ast.names
        .simple_spelling(ast.decls.get(key).name(), ast.symbols())
        .unwrap_or_else(|| format!("{:?}", ast.decls.get(key).name()))
}

fn group_row_summaries(fe: &FrontEnd<'_, '_>, site: WrittenRefId) -> Vec<RowSummary> {
    let ast = fe.ast;
    let refs = &ast.written_refs;
    let ix = refs.selection_coverage_index(ast, fe.sm);
    let group = refs.selection_group(ast, &ix, site).unwrap();
    let mut members: Vec<WrittenRefId> =
        std::iter::once(site).chain(group.twins.iter().copied()).collect();
    members.sort_unstable();
    members.dedup();

    let mut out = Vec::new();
    for (_, r) in refs.specs() {
        if members.contains(&r.entry) {
            let is_builtin = r.flags & SPEC_BUILTIN != 0;
            let is_failure = !is_builtin && r.entity.is_none();
            out.push(RowSummary {
                is_spec: true,
                is_builtin,
                is_failure,
                selected_name: r.entity.map(|d| decl_unqualified_name(ast, d)),
            });
        }
    }
    for (key_id, _) in refs.subst_keys() {
        for r in refs.subst_rows(key_id) {
            if members.contains(&r.entry) && r.flags & SUBST_DEPENDENT == 0 {
                let is_builtin = r.flags & SPEC_BUILTIN != 0;
                let is_failure = !is_builtin && r.entity.is_none();
                out.push(RowSummary {
                    is_spec: false,
                    is_builtin,
                    is_failure,
                    selected_name: r.entity.map(|d| decl_unqualified_name(ast, d)),
                });
            }
        }
    }
    out.sort();
    out
}

#[allow(clippy::too_many_arguments, reason = "test helper comparing original and edited unit rows")]
fn assert_edited_rows_preserved(
    compat: u8,
    std_flag: &str,
    orig_src: &str,
    orig_needle: &str,
    orig_prefix: &str,
    edited_src: &str,
    edited_needle: &str,
    edited_prefix: &str,
    role: RefRole,
) {
    assert_edited_rows_preserved_nth(
        compat,
        std_flag,
        (orig_src, orig_needle, 0, orig_prefix),
        (edited_src, edited_needle, 0, edited_prefix),
        role,
    );
}

fn assert_edited_rows_preserved_nth(
    compat: u8,
    std_flag: &str,
    (orig_src, orig_needle, orig_nth, orig_prefix): (&str, &str, usize, &str),
    (edited_src, edited_needle, edited_nth, edited_prefix): (&str, &str, usize, &str),
    role: RefRole,
) {
    let orig_rows = parse_dep(compat, std_flag, true, &[], orig_src, |fe| {
        let site = dep_ref_at_nth(fe, orig_src, orig_needle, orig_nth, orig_prefix, role);
        group_row_summaries(fe, site)
    });
    let edited_rows = parse_dep(compat, std_flag, true, &[], edited_src, |fe| {
        let site = dep_ref_at_nth(fe, edited_src, edited_needle, edited_nth, edited_prefix, role);
        group_row_summaries(fe, site)
    });
    assert_eq!(orig_rows, edited_rows, "compat={compat}: edited unit rows diverged from original");
}

// ---------------------------------------------------------------------------
// Required cases 1..12
// ---------------------------------------------------------------------------

/// `[temp.dep.candidate]/1`, `[basic.lookup.unqual]`, `[over.match.best]`:
/// moving a dependent call away from its namespace exposes a global competing
/// function template (`Gained`) or certifies when no global candidate exists.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "refusing and admissible twins with clang and Kiln oracles"
)]
fn case_01_call_gained_vs_admissible() {
    let refusing = "\
template <class T>
int f(T, int) { return 2; }
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let refusing_edited = "\
template <class T>
int f(T, int) { return 2; }
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
}
namespace modern::inner {
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return modern::inner::holder(legacy::inner::X{}); }
";
    let admissible = "\
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let admissible_edited = "\
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
}
namespace modern::inner {
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return modern::inner::holder(legacy::inner::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], refusing, |fe| {
            let site = dep_ref_at(fe, refusing, "f(t, 0)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                refusing,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::Gained { member, .. }) if member == site
                ),
                "compat={compat}: expected Gained"
            );
        });
        if let (Some(orig_rc), Some(edit_rc)) = (
            clang_run(compat, "-std=c++20", "c01_ref_orig", refusing),
            clang_run(compat, "-std=c++20", "c01_ref_edit", refusing_edited),
        ) {
            assert_eq!(orig_rc, 1);
            assert_eq!(edit_rc, 2);
        }

        parse_dep(compat, "-std=c++20", true, &[], admissible, |fe| {
            let site = dep_ref_at(fe, admissible, "f(t, 0)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                admissible,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.definition.len(), 1);
            assert!(lost.adl.is_empty());
            assert_eq!(lost.adl_scope, AdlScope::RecordedRows);
        });
        assert_clang_matches(compat, "-std=c++20", "c01_adm", admissible, admissible_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            admissible,
            "f(t, 0)",
            "",
            admissible_edited,
            "f(t, 0)",
            "",
            RefRole::Expr,
        );
    }
}

/// `[over.match.oper]/3.2`, `[temp.dep.candidate]/1`: dependent binary
/// operator unqualified lookup gains a global `operator+` template (`Gained`)
/// or certifies when none is gained.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "refusing and admissible twins with clang and Kiln oracles"
)]
fn case_02_operator_gained_vs_admissible() {
    let refusing = "\
template <class T>
int operator+(T, int) { return 2; }
namespace legacy::inner {
struct X {};
int operator+(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) { return t + 0; }
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let refusing_edited = "\
template <class T>
int operator+(T, int) { return 2; }
namespace legacy::inner {
struct X {};
int operator+(X, long) { return 1; }
}
namespace modern::inner {
template <class T>
int holder(T t) { return t + 0; }
}
int main() { return modern::inner::holder(legacy::inner::X{}); }
";
    let admissible = "\
namespace legacy::inner {
struct X {};
int operator+(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) { return t + 0; }
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let admissible_edited = "\
namespace legacy::inner {
struct X {};
int operator+(X, long) { return 1; }
}
namespace modern::inner {
template <class T>
int holder(T t) { return t + 0; }
}
int main() { return modern::inner::holder(legacy::inner::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], refusing, |fe| {
            let site = dep_ref_at(fe, refusing, "t + 0", "t ", RefRole::Operator);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                refusing,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::Gained { member, .. }) if member == site
                ),
                "compat={compat}: expected Gained"
            );
        });
        if let (Some(orig_rc), Some(edit_rc)) = (
            clang_run(compat, "-std=c++20", "c02_ref_orig", refusing),
            clang_run(compat, "-std=c++20", "c02_ref_edit", refusing_edited),
        ) {
            assert_eq!(orig_rc, 1);
            assert_eq!(edit_rc, 2);
        }

        parse_dep(compat, "-std=c++20", true, &[], admissible, |fe| {
            let site = dep_ref_at(fe, admissible, "t + 0", "t ", RefRole::Operator);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                admissible,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.definition.len(), 1);
            assert!(lost.adl.is_empty());
        });
        assert_clang_matches(compat, "-std=c++20", "c02_adm", admissible, admissible_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            admissible,
            "t + 0",
            "t ",
            admissible_edited,
            "t + 0",
            "t ",
            RefRole::Operator,
        );
    }
}

/// `[basic.lookup.unqual]`, `[temp.dep.candidate]/1`: removing an inner hider
/// exposes an enclosing namespace's function template (`Gained`), or certifies
/// when no enclosing candidate exists.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "refusing and admissible twins with clang and Kiln oracles"
)]
fn case_03_hider_moves_outer_gained_vs_admissible() {
    let refusing = "\
namespace legacy {
template <class T>
int f(T, int) { return 2; }
}
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let refusing_edited = "\
namespace legacy {
template <class T>
int f(T, int) { return 2; }
}
namespace modern::inner {
struct X {};
int f(X, long) { return 1; }
}
namespace legacy::inner {
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::inner::holder(modern::inner::X{}); }
";
    let admissible = "\
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let admissible_edited = "\
namespace modern::inner {
struct X {};
int f(X, long) { return 1; }
}
namespace legacy::inner {
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::inner::holder(modern::inner::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], refusing, |fe| {
            let site = dep_ref_at(fe, refusing, "f(t, 0)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[1];
            let session = cut_two(
                fe,
                refusing,
                op,
                "// CUT",
                SplitSide::Moved,
                SplitSide::Retained,
                "modern",
            );
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::Gained { member, .. }) if member == site
                ),
                "compat={compat}: expected Gained when outer legacy::f is exposed"
            );
        });
        if let (Some(orig_rc), Some(edit_rc)) = (
            clang_run(compat, "-std=c++20", "c03_ref_orig", refusing),
            clang_run(compat, "-std=c++20", "c03_ref_edit", refusing_edited),
        ) {
            assert_eq!(orig_rc, 1);
            assert_eq!(edit_rc, 2);
        }

        parse_dep(compat, "-std=c++20", true, &[], admissible, |fe| {
            let site = dep_ref_at(fe, admissible, "f(t, 0)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                admissible,
                op,
                "// CUT",
                SplitSide::Moved,
                SplitSide::Retained,
                "modern",
            );
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.definition.len(), 1);
            assert!(lost.adl.is_empty());
        });
        assert_clang_matches(compat, "-std=c++20", "c03_adm", admissible, admissible_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            admissible,
            "f(t, 0)",
            "",
            admissible_edited,
            "f(t, 0)",
            "",
            RefRole::Expr,
        );
    }
}

/// `[basic.lookup.unqual]`, `[temp.dep.candidate]/1`: moving into an existing
/// destination namespace that already declares a competing template refuses
/// `GainedExisting`, and certifies when the destination has no such candidate.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "refusing and admissible twins with clang and Kiln oracles"
)]
fn case_04_existing_destination_gained_existing_vs_admissible() {
    let refusing = "\
namespace types {
struct X {};
int f(X, long) { return 1; }
}
namespace modern {
template <class T>
int f(T, int) { return 2; }
}
namespace legacy {
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::holder(types::X{}); }
";
    let refusing_edited = "\
namespace types {
struct X {};
int f(X, long) { return 1; }
}
namespace modern {
template <class T>
int f(T, int) { return 2; }
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return modern::holder(types::X{}); }
";
    let admissible = "\
namespace types {
struct X {};
int f(X, long) { return 1; }
}
namespace modern {
int unrelated() { return 0; }
}
namespace legacy {
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::holder(types::X{}); }
";
    let admissible_edited = "\
namespace types {
struct X {};
int f(X, long) { return 1; }
}
namespace modern {
int unrelated() { return 0; }
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return modern::holder(types::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], refusing, |fe| {
            let site = dep_ref_at(fe, refusing, "f(t, 0)", "", RefRole::Expr);
            let legacy_ns = ns(fe.ast, &["legacy"]);
            let modern_sym = fe.ast.symbols().intern("modern");
            let path = [modern_sym];
            let cf =
                NsCounterfactual { rename_ns: &[(legacy_ns, &path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::GainedExisting { member, .. }) if member == site
                ),
                "compat={compat}: expected GainedExisting"
            );
        });
        if let (Some(orig_rc), Some(edit_rc)) = (
            clang_run(compat, "-std=c++20", "c04_ref_orig", refusing),
            clang_run(compat, "-std=c++20", "c04_ref_edit", refusing_edited),
        ) {
            assert_eq!(orig_rc, 1);
            assert_eq!(edit_rc, 2);
        }

        parse_dep(compat, "-std=c++20", true, &[], admissible, |fe| {
            let site = dep_ref_at(fe, admissible, "f(t, 0)", "", RefRole::Expr);
            let legacy_ns = ns(fe.ast, &["legacy"]);
            let modern_sym = fe.ast.symbols().intern("modern");
            let path = [modern_sym];
            let cf =
                NsCounterfactual { rename_ns: &[(legacy_ns, &path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert!(lost.is_empty());
        });
        assert_clang_matches(compat, "-std=c++20", "c04_adm", admissible, admissible_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            admissible,
            "f(t, 0)",
            "",
            admissible_edited,
            "f(t, 0)",
            "",
            RefRole::Expr,
        );
    }
}

/// The answers of the three sessions that rename `legacy` to `acme`: the whole
/// rename, the nested split segments of the rename rule, and the retained
/// openings (every opening of `legacy` moves).
fn rename_answers<T>(
    fe: &FrontEnd<'_, '_>,
    answer: impl Fn(&RequalSession<'_, '_>) -> T,
) -> [(&'static str, T); 3] {
    let ast = fe.ast;
    let pp = fe.pp.record().unwrap();
    let (legacy, acme) = (ast.symbols().intern("legacy"), ast.symbols().intern("acme"));
    let path = [acme];
    let cf =
        NsCounterfactual { rename_ns: &[(ns(ast, &["legacy"]), &path)], ..NsCounterfactual::NONE };
    let whole = RequalSession::new(ast, fe.sm, pp, &cf);
    let plan = rename_rule_plan(ast, fe.sm, &[legacy], &path).unwrap();
    let nested = RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        pp,
        plan.root,
        &plan.edited_openings,
        &plan.segments,
        plan.new_name,
        &[],
    )
    .unwrap();
    let retained = split_openings(fe, &openings_named(fe, "legacy"), "acme");
    [
        ("whole", answer(&whole)),
        ("nested segments", answer(&nested)),
        ("retained openings", answer(&retained)),
    ]
}

/// The function template `f` that `src` declares at `needle`.
fn template_at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> DeclId {
    let at = fe.sm.offset_of(loc_in(fe, src, needle, ""));
    let ast = fe.ast;
    ast.decls
        .ids()
        .find(|&d| {
            let decl = ast.decls.get(d);
            decl.kind() == DeclKind::FunctionTemplate && fe.sm.offset_of(decl.loc()) == at
        })
        .unwrap_or_else(|| panic!("no function template at {needle:?}"))
}

/// `[namespace.def.general]/2`, `[basic.lookup.unqual]`: a split session whose
/// new root reopens `acme` names the unmoved member of `acme` that a dependent
/// call gains as `GainedExisting`, like the whole rename (WP-6068).
#[test]
fn a_split_onto_an_existing_namespace_names_the_gain_from_it() {
    // The member of `acme`, and the namespace chain of `holder`.
    let cases = [
        ("template <class T> int f(T, int) { return 1; }", "legacy"),
        ("namespace D { template <class T> int f(T, int) { return 1; } }", "legacy::D"),
        ("inline namespace v1 { template <class T> int f(T, int) { return 1; } }", "legacy"),
        (
            "namespace D { inline namespace v1 { template <class T> int f(T, int) { return 1; } } }",
            "legacy::D",
        ),
    ];
    for (member, home) in cases {
        let src = |home: &str| {
            format!(
                "namespace acme {{ {member} }}\n\
                 namespace types {{ struct X {{}}; inline int f(X, long) {{ return 7; }} }}\n\
                 namespace {home} {{ template <class T> int holder(T t) {{ return f(t, 0); }} }}\n\
                 int main() {{ return {home}::holder(types::X{{}}); }}\n"
            )
        };
        let (original, edited) = (src(home), src(&home.replace("legacy", "acme")));
        for (compat, std_flag) in [(19u8, "-std=c++17"), (22u8, "-std=c++20")] {
            parse_dep(compat, std_flag, true, &[], &original, |fe| {
                let site = dep_ref_at(fe, &original, "f(t, 0)", "", RefRole::Expr);
                let decl = template_at(fe, &original, "f(T, int)");
                let name = DeclName::ident(fe.ast.symbols().intern("f"));
                let expected = R::GainedExisting { member: site, name, decl, found: decl };
                for (road, answer) in rename_answers(fe, |session| {
                    dependent_site_admissible(session, site, TemplateIdObserver::CXX20)
                }) {
                    assert_eq!(answer, Err(expected), "compat={compat} {road}\n{original}");
                }
            });
            if let (Some(before), Some(after)) = (
                clang_run(compat, std_flag, "wp6068_orig", &original),
                clang_run(compat, std_flag, "wp6068_edit", &edited),
            ) {
                assert_eq!((before, after), (7, 1), "compat={compat}\n{original}");
            }
        }
    }
}

/// The same for a planned qualified spelling of the call: `acme::f` finds the
/// moved overload and the one that `acme` already has.
#[test]
fn a_qualified_dependent_spelling_names_the_gain_from_a_reopened_namespace() {
    for member in [
        "template <class T> int f(T, long) { return 1; }",
        "inline namespace v1 { template <class T> int f(T, long) { return 1; } }",
    ] {
        let src = format!(
            "namespace acme {{ {member} }}\n\
             namespace legacy {{\n\
             template <class T> int f(T, int) {{ return 7; }}\n\
             template <class T> int holder(T t) {{ return f(t, 0); }}\n\
             }}\n\
             int main() {{ return legacy::holder(1); }}\n"
        );
        for (compat, std_flag) in [(19u8, "-std=c++17"), (22u8, "-std=c++20")] {
            parse_dep(compat, std_flag, true, &[], &src, |fe| {
                let site = dep_ref_at(fe, &src, "f(t, 0)", "", RefRole::Expr);
                let decl = template_at(fe, &src, "f(T, long)");
                let name = DeclName::ident(fe.ast.symbols().intern("f"));
                let acme = [fe.ast.symbols().intern("acme")];
                let expected = DependentRespellRefusal::GainedExisting {
                    member: site,
                    name,
                    decl,
                    found: decl,
                };
                for (road, answer) in rename_answers(fe, |session| {
                    let spelling = DependentRespellSpelling::rooted(&acme);
                    let observer = TemplateIdObserver::CXX20;
                    dependent_site_respell_admissible(session, site, spelling, observer)
                }) {
                    assert_eq!(answer.err(), Some(expected), "compat={compat} {road}\n{src}");
                }
            });
        }
    }
}

/// The controls: a gain that `acme` does not own stays `Gained`, and a site
/// that is admissible stays so, whether the new root is new or reopens `acme`.
#[test]
fn a_reopened_namespace_moves_no_other_answer_of_a_dependent_call() {
    for acme in ["", "namespace acme { int unrelated(); }\n"] {
        let moved = "namespace legacy { template <class T> int holder(T t) { return f(t, 0); } }\n\
             int main() { return legacy::holder(types::X{}); }\n";
        let types = "namespace types { struct X {}; inline int f(X, long) { return 7; } }\n";
        let admissible = format!("{acme}{types}{moved}");
        // `legacy::f` stays and no longer hides the one at file scope.
        let exposed = format!(
            "{acme}{types}template <class T> int f(T, int) {{ return 1; }}\n\
             namespace legacy {{ int f(int*); }}\n{moved}"
        );
        for (compat, std_flag) in [(19u8, "-std=c++17"), (22u8, "-std=c++20")] {
            parse_dep(compat, std_flag, true, &[], &admissible, |fe| {
                let site = dep_ref_at(fe, &admissible, "f(t, 0)", "", RefRole::Expr);
                for (road, answer) in rename_answers(fe, |session| {
                    dependent_site_admissible(session, site, TemplateIdObserver::CXX20)
                }) {
                    let lost = answer.unwrap_or_else(|e| panic!("{road} {e:?}\n{admissible}"));
                    assert!(lost.is_empty(), "compat={compat} {road} {lost:?}\n{admissible}");
                }
            });
            parse_dep(compat, std_flag, true, &[], &exposed, |fe| {
                let site = dep_ref_at(fe, &exposed, "f(t, 0)", "", RefRole::Expr);
                let decl = template_at(fe, &exposed, "f(T, int)");
                let name = DeclName::ident(fe.ast.symbols().intern("f"));
                let session = split_openings(fe, &openings_named(fe, "legacy")[1..], "acme");
                assert_eq!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::Gained { member: site, name, decl, found: decl }),
                    "compat={compat}\n{exposed}"
                );
            });
        }
    }
}

/// `[basic.lookup.argdep]/1`, `[basic.lookup.unqual]`: exposing a non-function
/// (variable, class, or class template) changes call parsing and suppresses
/// ADL, refusing `ShapeChanged`.
#[test]
fn case_05_shape_changed_var_class_and_class_template() {
    let cases = [
        ("var", "int f = 0;"),
        ("class", "struct f {};"),
        ("class_tmpl", "template <class T> struct f {};"),
    ];
    for (tag, global_decl) in cases {
        let src = format!(
            "\
{global_decl}
namespace legacy::inner {{
struct X {{}};
int f(X, long) {{ return 1; }}
// CUT
template <class T>
int holder(T t) {{ return f(t, 0); }}
}}
int main() {{ return legacy::inner::holder(legacy::inner::X{{}}); }}
"
        );
        let edited = format!(
            "\
{global_decl}
namespace legacy::inner {{
struct X {{}};
int f(X, long) {{ return 1; }}
}}
namespace modern::inner {{
template <class T>
int holder(T t) {{ return f(t, 0); }}
}}
int main() {{ return modern::inner::holder(legacy::inner::X{{}}); }}
"
        );
        for compat in [19u8, 22u8] {
            parse_dep(compat, "-std=c++20", true, &[], &src, |fe| {
                let site = dep_ref_at(fe, &src, "f(t, 0)", "", RefRole::Expr);
                let op = openings_named(fe, "legacy")[0];
                let session = cut_two(
                    fe,
                    &src,
                    op,
                    "// CUT",
                    SplitSide::Retained,
                    SplitSide::Moved,
                    "modern",
                );
                assert!(
                    matches!(
                        dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                        Err(R::ShapeChanged { member, decl: Some(_), .. }) if member == site
                    ),
                    "compat={compat} {tag}: expected ShapeChanged"
                );
            });
            clang_must_reject(compat, "-std=c++20", &[], &format!("c05_{tag}"), &edited);
        }
    }
}

/// `[namespace.udir]/2`, `[basic.lookup.unqual]`: an enclosing block-scope
/// `using namespace` places nominated members at the nearest common enclosing
/// namespace of the function's projected namespace and the projected nominee.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers split gain, existing-destination hiding, and admissible twin"
)]
fn case_06_block_scope_using_directive() {
    let refusing_split = "\
namespace legacy::util {
template <class T>
int f(T, int) { return 2; }
}
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) {
  using namespace util;
  return f(t, 0);
}
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let refusing_existing = "\
namespace modern {
template <class T>
int f(T, int) { return 3; }
// PASTE
}
namespace legacy::util {
template <class T>
int f(T, int) { return 2; }
}
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
template <class T>
int holder(T t) {
  using namespace util;
  return f(t, 0);
}
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let admissible = "\
namespace legacy::util {
int other() { return 0; }
}
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) {
  using namespace util;
  return f(t, 0);
}
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let admissible_edited = "\
namespace legacy::util {
int other() { return 0; }
}
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
}
namespace modern::inner {
template <class T>
int holder(T t) {
  using namespace legacy::util;
  return f(t, 0);
}
}
int main() { return modern::inner::holder(legacy::inner::X{}); }
";
    for compat in [19u8, 22u8] {
        // (a) Split to fresh `modern`: `util::f` appears at TU scope -> Gained.
        parse_dep(compat, "-std=c++20", true, &[], refusing_split, |fe| {
            let site = dep_ref_at(fe, refusing_split, "f(t, 0)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[1];
            let session = cut_two(
                fe,
                refusing_split,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::Gained { member, .. }) if member == site
                ),
                "compat={compat}: expected Gained from block-scope using-directive"
            );
        });

        // (b) Move `holder` into existing `modern` (which declares `modern::f`):
        // `modern::f` hides `util::f` at TU scope -> GainedExisting.
        parse_dep(compat, "-std=c++20", true, &[], refusing_existing, |fe| {
            let ast = fe.ast;
            let site = dep_ref_at(fe, refusing_existing, "f(t, 0)", "", RefRole::Expr);
            let legacy_inner = ns(ast, &["legacy", "inner"]);
            let modern_ns = ns(ast, &["modern"]);
            let holder = ast
                .lookup_local(legacy_inner, DeclName::ident(ast.symbols().intern("holder")))
                .single()
                .unwrap();
            let paste = loc_in(fe, refusing_existing, "// PASTE", "");
            let remove = [(NsRef::Real(legacy_inner), holder)];
            let add = [(NsRef::Real(modern_ns), holder)];
            let placements = [(holder, paste)];
            let cf = NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };
            let session = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &cf,
                &placements,
            )
            .unwrap();
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::GainedExisting { member, .. }) if member == site
                ),
                "compat={compat}: expected GainedExisting with util::f hidden"
            );
        });

        // (c) Admissible twin: `util` has no `f` -> Ok.
        parse_dep(compat, "-std=c++20", true, &[], admissible, |fe| {
            let site = dep_ref_at(fe, admissible, "f(t, 0)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[1];
            let session = cut_two(
                fe,
                admissible,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.definition.len(), 1);
        });
        assert_clang_matches(compat, "-std=c++20", "c06_adm", admissible, admissible_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            admissible,
            "f(t, 0)",
            "",
            admissible_edited,
            "f(t, 0)",
            "",
            RefRole::Expr,
        );
    }
}

/// `[temp.dep.candidate]/1`, `[over.match.best]`: a selection found by both
/// ordinary lookup and ADL stays valid when ordinary lookup retains it, while
/// reporting both lost definition-set and lost ADL candidates.
#[test]
fn case_07_definition_and_adl_both_lose_candidates() {
    let src = "\
namespace legacy {
struct W {};
int f(W) { return 10; }
struct X {};
// CUT
int f(X) { return 1; }
template <class T>
int holder(T t) { return f(t); }
}
int main() { return legacy::holder(legacy::X{}); }
";
    let edited = "\
namespace legacy {
struct W {};
int f(W) { return 10; }
struct X {};
}
namespace modern {
int f(legacy::X) { return 1; }
template <class T>
int holder(T t) { return f(t); }
}
int main() { return modern::holder(legacy::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
            let site = dep_ref_at(fe, src, "f(t)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session =
                cut_two(fe, src, op, "// CUT", SplitSide::Retained, SplitSide::Moved, "modern");
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.definition.len(), 1, "compat={compat}: expected f(W) lost from Def");
            assert_eq!(lost.adl.len(), 1, "compat={compat}: expected f(X) lost from ADL");
        });
        assert_clang_matches(compat, "-std=c++20", "c07", src, edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            src,
            "f(t)",
            "",
            edited,
            "f(t)",
            "",
            RefRole::Expr,
        );
    }
}

/// `[basic.lookup.argdep]/3-4`, `[temp.dep.candidate]/1`: an ADL-only
/// selection refuses `SelectedLost` when the argument type moves away from its
/// candidate and certifies when both move together.
#[test]
fn case_08_adl_only_selected_lost_vs_admissible() {
    let src = "\
namespace legacy {
template <class T>
int holder(T t) { return f(t); }
}
namespace legacy {
struct X {};
}
namespace legacy {
int f(X) { return 7; }
}
int main() { return legacy::holder(legacy::X{}); }
";
    let refusing_edited = "\
namespace legacy {
template <class T>
int holder(T t) { return f(t); }
}
namespace modern {
struct X {};
}
namespace legacy {
int f(modern::X) { return 7; }
}
int main() { return legacy::holder(modern::X{}); }
";
    let admissible_edited = "\
namespace legacy {
template <class T>
int holder(T t) { return f(t); }
}
namespace modern {
struct X {};
}
namespace modern {
int f(X) { return 7; }
}
int main() { return legacy::holder(modern::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
            let site = dep_ref_at(fe, src, "f(t)", "", RefRole::Expr);
            let ops = openings_named(fe, "legacy");
            assert_eq!(ops.len(), 3);
            let s_ref = split_openings(fe, &[ops[1]], "modern");
            assert!(
                matches!(
                    dependent_site_admissible(&s_ref, site, TemplateIdObserver::CXX20),
                    Err(R::SelectedLost { .. })
                ),
                "compat={compat}: expected SelectedLost when X moves without f"
            );

            let s_adm = split_openings(fe, &[ops[1], ops[2]], "modern");
            let lost = dependent_site_admissible(&s_adm, site, TemplateIdObserver::CXX20).unwrap();
            assert!(lost.is_empty());
        });
        clang_must_reject(compat, "-std=c++20", &[], "c08_ref", refusing_edited);
        assert_clang_matches(compat, "-std=c++20", "c08_adm", src, admissible_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            src,
            "f(t)",
            "",
            admissible_edited,
            "f(t)",
            "",
            RefRole::Expr,
        );
    }
}

/// `[over.match.oper]/3.4`, `[over.match.oper]/4`, `[basic.scope.scope]/4`:
/// separating or introducing a corresponding `operator!=` in an `operator==`
/// candidate's namespace refuses `RewriteTargetChanged`, while an unrelated
/// `operator!=` with distinct parameter types certifies.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers non-reversed and oracle-visible reversed comparison rewrites"
)]
fn case_09_rewritten_comparison_non_reversed_and_oracle_visible_reversed() {
    // Part A: non-reversed `a != b` (`operator==(X, X)` and later `operator!=(X, X)`).
    let non_rev = "\
namespace types { struct X {}; }
namespace legacy {
bool operator==(types::X, types::X) { return true; }
template <class T>
bool ne(T a, T b) { return a != b; }
}
namespace legacy {
bool operator!=(types::X, types::X) { return false; }
}
int main() { return legacy::ne(types::X{}, types::X{}) ? 1 : 0; }
";
    let non_rev_adm_edited = "\
namespace types { struct X {}; }
namespace modern {
bool operator==(types::X, types::X) { return true; }
template <class T>
bool ne(T a, T b) { return a != b; }
}
namespace modern {
bool operator!=(types::X, types::X) { return false; }
}
int main() { return modern::ne(types::X{}, types::X{}) ? 1 : 0; }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], non_rev, |fe| {
            let site = dep_ref_at(fe, non_rev, "a != b", "a ", RefRole::Operator);
            let ops = openings_named(fe, "legacy");
            assert_eq!(ops.len(), 2);

            // Moving only the `operator!=` opening splits it from `operator==`.
            let s_ref = split_openings(fe, &[ops[1]], "modern");
            assert!(
                matches!(
                    dependent_site_admissible(&s_ref, site, TemplateIdObserver::CXX20),
                    Err(R::RewriteTargetChanged { .. })
                ),
                "compat={compat}: expected RewriteTargetChanged on non-reversed split"
            );

            // Moving both openings keeps `operator==` and `operator!=` together.
            let s_adm = split_openings(fe, &[ops[0], ops[1]], "modern");
            let lost = dependent_site_admissible(&s_adm, site, TemplateIdObserver::CXX20).unwrap();
            assert!(lost.is_empty());
        });
        assert_clang_matches(compat, "-std=c++20", "c09a_adm", non_rev, non_rev_adm_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            non_rev,
            "a != b",
            "a ",
            non_rev_adm_edited,
            "a != b",
            "a ",
            RefRole::Operator,
        );
    }

    // Part B: oracle-visible reversed `a != b` on `(X, Y)` moving into existing `modern`.
    let rev_refusing = "\
namespace types {
struct X {};
struct Y {};
}
namespace legacy {
bool operator==(types::Y, types::X) { return true; }
template <class A, class B>
bool ne(A a, B b) { return a != b; }
}
namespace modern {
bool operator!=(types::Y, types::X) { return false; }
}
int main() { return legacy::ne(types::X{}, types::Y{}) ? 1 : 0; }
";
    let rev_refusing_edited = "\
namespace types {
struct X {};
struct Y {};
}
namespace modern {
bool operator==(types::Y, types::X) { return true; }
template <class A, class B>
bool ne(A a, B b) { return a != b; }
}
namespace modern {
bool operator!=(types::Y, types::X) { return false; }
}
int main() { return modern::ne(types::X{}, types::Y{}) ? 1 : 0; }
";
    let rev_adm_other_ne = "\
namespace types {
struct X {};
struct Y {};
struct Z {};
}
namespace legacy {
bool operator==(types::Y, types::X) { return true; }
template <class A, class B>
bool ne(A a, B b) { return a != b; }
}
namespace modern {
bool operator!=(types::Z, types::Z) { return false; }
}
int main() { return legacy::ne(types::X{}, types::Y{}) ? 1 : 0; }
";
    let rev_adm_other_ne_edited = "\
namespace types {
struct X {};
struct Y {};
struct Z {};
}
namespace modern {
bool operator==(types::Y, types::X) { return true; }
template <class A, class B>
bool ne(A a, B b) { return a != b; }
}
namespace modern {
bool operator!=(types::Z, types::Z) { return false; }
}
int main() { return modern::ne(types::X{}, types::Y{}) ? 1 : 0; }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], rev_refusing, |fe| {
            let site = dep_ref_at(fe, rev_refusing, "a != b", "a ", RefRole::Operator);
            let legacy_ns = ns(fe.ast, &["legacy"]);
            let modern_sym = fe.ast.symbols().intern("modern");
            let path = [modern_sym];
            let cf =
                NsCounterfactual { rename_ns: &[(legacy_ns, &path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::RewriteTargetChanged { .. })
                ),
                "compat={compat}: expected RewriteTargetChanged for reversed candidate"
            );
        });
        clang_must_reject(compat, "-std=c++20", &[], "c09b_ref", rev_refusing_edited);

        parse_dep(compat, "-std=c++20", true, &[], rev_adm_other_ne, |fe| {
            let site = dep_ref_at(fe, rev_adm_other_ne, "a != b", "a ", RefRole::Operator);
            let legacy_ns = ns(fe.ast, &["legacy"]);
            let modern_sym = fe.ast.symbols().intern("modern");
            let path = [modern_sym];
            let cf =
                NsCounterfactual { rename_ns: &[(legacy_ns, &path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert!(lost.is_empty());
        });
        assert_clang_matches(
            compat,
            "-std=c++20",
            "c09b_adm",
            rev_adm_other_ne,
            rev_adm_other_ne_edited,
        );
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            rev_adm_other_ne,
            "a != b",
            "a ",
            rev_adm_other_ne_edited,
            "a != b",
            "a ",
            RefRole::Operator,
        );
    }
}

/// `[temp.names]/3`, `[basic.lookup.argdep]/1`: an unqualified template-id call
/// whose template moves out of ordinary lookup refuses in C++17
/// (`RequiresCxx20AssumedTemplate`) and certifies in C++20+ when no competing
/// candidate is gained.
#[test]
fn case_10_template_id_basis_cxx17_and_cxx20() {
    let base = "\
namespace legacy::endian {
enum class order { little };
template <class V, int A>
V read(const void*, order) { return V(A); }
// CUT
template <class V, int A>
V readNext(const void* p, order o) { return read<V, A>(p, o); }
}
int main() { return legacy::endian::readNext<int, 5>(nullptr, legacy::endian::order::little); }
";
    let base_edited = "\
namespace legacy::endian {
enum class order { little };
template <class V, int A>
V read(const void*, order) { return V(A); }
}
namespace modern::endian {
template <class V, int A>
V readNext(const void* p, legacy::endian::order o) { return read<V, A>(p, o); }
}
int main() { return modern::endian::readNext<int, 5>(nullptr, legacy::endian::order::little); }
";
    let with_global =
        format!("template <class V, int A> V read(const void*, auto) {{ return V(99); }}\n{base}");
    let uninstantiated = "\
namespace legacy::endian {
enum class order { little };
template <class V, int A>
V read(const void*, order) { return V(A); }
// CUT
template <class V, int A>
V readNext(const void* p, order o) { return read<V, A>(p, o); }
}
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], base, |fe| {
            let site = dep_ref_at(fe, base, "read<V, A>(p, o)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session =
                cut_two(fe, base, op, "// CUT", SplitSide::Retained, SplitSide::Moved, "modern");

            assert_eq!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX17),
                Err(R::TemplateIdBasis(TemplateIdParseRefusal::RequiresCxx20AssumedTemplate)),
                "compat={compat}: expected RequiresCxx20AssumedTemplate in C++17"
            );

            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.definition.len(), 1);
            assert!(lost.adl.is_empty());
        });
        clang_must_reject(compat, "-std=c++17", &["-pedantic-errors"], "c10_cxx17", base_edited);
        assert_clang_matches(compat, "-std=c++20", "c10_cxx20", base, base_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            base,
            "read<V, A>(p, o)",
            "",
            base_edited,
            "read<V, A>(p, o)",
            "",
            RefRole::Expr,
        );

        parse_dep(compat, "-std=c++20", true, &[], &with_global, |fe| {
            let site = dep_ref_at(fe, &with_global, "read<V, A>(p, o)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                &with_global,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::Gained { member, .. }) if member == site
                ),
                "compat={compat}: expected Gained with global read template"
            );
        });

        parse_dep(compat, "-std=c++20", true, &[], uninstantiated, |fe| {
            let site = dep_ref_at(fe, uninstantiated, "read<V, A>(p, o)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                uninstantiated,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.definition.len(), 1);
            assert!(lost.adl.is_empty());
        });
    }
}

/// `[temp.constr.decl]`, `[temp.over.link]`: twin `requires`-clauses across
/// redeclarations share one selection group and yield identical answers and
/// refusal payloads from every member.
#[test]
fn case_11_selection_group_twins_requires_clause() {
    let refusing = "\
template <class T>
constexpr bool ok(T) { return false; }
namespace legacy {
struct X {};
constexpr bool ok(X) { return true; }
// CUT
template <class T> requires (ok(T{}))
int holder(T);
template <class T> requires (ok(T{}))
int holder(T) { return 4; }
}
int main() { return legacy::holder(legacy::X{}); }
";
    let admissible = "\
namespace legacy {
struct X {};
constexpr bool ok(X) { return true; }
// CUT
template <class T> requires (ok(T{}))
int holder(T);
template <class T> requires (ok(T{}))
int holder(T) { return 4; }
}
int main() { return legacy::holder(legacy::X{}); }
";
    let admissible_edited = "\
namespace legacy {
struct X {};
constexpr bool ok(X) { return true; }
}
namespace modern {
template <class T> requires (ok(T{}))
int holder(T);
template <class T> requires (ok(T{}))
int holder(T) { return 4; }
}
int main() { return modern::holder(legacy::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], refusing, |fe| {
            let m0 = dep_ref_at_nth(fe, refusing, "ok(T{})", 0, "", RefRole::Expr);
            let m1 = dep_ref_at_nth(fe, refusing, "ok(T{})", 1, "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                refusing,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            let r0 = dependent_site_admissible(&session, m0, TemplateIdObserver::CXX20);
            let r1 = dependent_site_admissible(&session, m1, TemplateIdObserver::CXX20);
            assert!(matches!(r0, Err(R::Gained { .. })), "compat={compat}: got {r0:?}");
            assert_eq!(r0, r1, "compat={compat}: both twin members must return identical refusal");
        });

        parse_dep(compat, "-std=c++20", true, &[], admissible, |fe| {
            let m0 = dep_ref_at_nth(fe, admissible, "ok(T{})", 0, "", RefRole::Expr);
            let m1 = dep_ref_at_nth(fe, admissible, "ok(T{})", 1, "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                admissible,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            let r0 = dependent_site_admissible(&session, m0, TemplateIdObserver::CXX20);
            let r1 = dependent_site_admissible(&session, m1, TemplateIdObserver::CXX20);
            assert!(r0.is_ok(), "compat={compat}: got {r0:?}");
            assert_eq!(r0, r1, "compat={compat}: both twin members must return identical Ok");
        });
        assert_clang_matches(compat, "-std=c++20", "c11_adm", admissible, admissible_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            admissible,
            "ok(T{})",
            "",
            admissible_edited,
            "ok(T{})",
            "",
            RefRole::Expr,
        );
    }
}

/// `[temp.over.link]/6`, `[temp.class]/3`: a member defined outside its class
/// repeats the class's head. Both copies of a name are checked, whichever of
/// them is asked, and a head that is not followed to its class refuses.
#[test]
fn case_11_class_head_copies_of_out_of_class_members() {
    let program = |before: &str, after: &str| {
        format!(
            "\
{before}namespace legacy {{
struct X {{}};
constexpr bool ok(X) {{ return true; }}
// CUT
template <class T> requires (ok(T{{}}))
struct Holder {{ int m(); }};
template <class T> requires (ok(T{{}}))
int Holder<T>::m() {{ return 4; }}
{after}}}
int main() {{ return legacy::Holder<legacy::X>{{}}.m(); }}
"
        )
    };
    let refusing = program("template <class T>\nconstexpr bool ok(T) { return false; }\n", "");
    let admissible = program("", "");
    let admissible_edited = "\
namespace legacy {
struct X {};
constexpr bool ok(X) { return true; }
}
namespace modern {
template <class T> requires (ok(T{}))
struct Holder { int m(); };
template <class T> requires (ok(T{}))
int Holder<T>::m() { return 4; }
}
int main() { return modern::Holder<legacy::X>{}.m(); }
";
    let befriended = program(
        "",
        "struct F { template <class U> requires (ok(U{})) friend int Holder<U>::m(); };\n",
    );
    for compat in [19u8, 22] {
        let answers = |src: &str| {
            parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
                let session = cut_two(
                    fe,
                    src,
                    openings_named(fe, "legacy")[0],
                    "// CUT",
                    SplitSide::Retained,
                    SplitSide::Moved,
                    "modern",
                );
                let sites =
                    [0, 1].map(|n| dep_ref_at_nth(fe, src, "ok(T{})", n, "", RefRole::Expr));
                let answers = sites.map(|site| {
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20)
                });
                (sites, answers)
            })
        };
        let (_, [class, copy]) = answers(&refusing);
        assert!(matches!(class, Err(R::Gained { .. })), "compat={compat}: got {class:?}");
        assert_eq!(class, copy, "compat={compat}");

        let (sites, [class, copy]) = answers(&admissible);
        let lost: Vec<_> =
            class.as_ref().unwrap().definition.iter().map(|lost| lost.member).collect();
        assert_eq!(lost, sites, "compat={compat}: both copies lose the moved candidate");
        assert_eq!(class, copy, "compat={compat}");

        let (_, answers) = answers(&befriended);
        for answer in answers {
            assert!(
                matches!(answer, Err(R::NoEvidence(N::Coverage(CoverageGap::OpenGroup { .. })))),
                "compat={compat}: got {answer:?}"
            );
        }
        assert_clang_matches(compat, "-std=c++20", "c11_member", &admissible, admissible_edited);
    }
}

/// Evidence gates (`[module.unit]`, `[cpp.replace]`, selection coverage):
/// active modules, macro-expanded sites, disabled keys, uncovered member
/// variable templates, and open selection groups fail closed with `NoEvidence`.
#[test]
#[allow(clippy::too_many_lines, reason = "covers all five evidence-gate refusal subcases")]
fn case_12_evidence_gates() {
    // (a) Module unit -> ModulesActive
    let mod_src = "\
export module dep_gate_mod;
namespace legacy {
struct X {};
int f(X, long) { return 1; }
template <class T>
int holder(T t) { return f(t, 0); }
}
";
    // (b) Macro body -> MacroSite
    let macro_src = "\
#define CALL_F(x) f(x, 0)
namespace legacy {
struct X {};
int f(X, long) { return 1; }
template <class T>
int holder(T t) { return CALL_F(t); }
}
int main() { return legacy::holder(legacy::X{}); }
";
    // (c) Keys off -> Coverage(KeysOff)
    let plain_src = "\
namespace legacy {
struct X {};
int f(X, long) { return 1; }
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::holder(legacy::X{}); }
";
    // (d) Redeclared member variable template -> Coverage(Uncovered(MemberVarTemplate))
    let mvt_src = "\
namespace legacy {
struct X {};
constexpr int f(X) { return 1; }
struct S {
  template <class T>
  static const int val;
};
template <class T>
const int S::val = f(T{});
}
int main() { return legacy::S::val<legacy::X>; }
";
    // (e) Open group (declaration of `ok` between two declarations of `holder`)
    let open_group_src = "\
namespace legacy {
struct X {};
constexpr bool ok(X) { return true; }
template <class T> requires (ok(T{}))
int holder(T);
constexpr bool ok(int) { return true; }
template <class T> requires (ok(T{}))
int holder(T) { return 1; }
}
int main() { return legacy::holder(legacy::X{}); }
";

    for compat in [19u8, 22u8] {
        // (a)
        parse_dep(compat, "-std=c++20", true, &[], mod_src, |fe| {
            let site = dep_ref_at(fe, mod_src, "f(t, 0)", "", RefRole::Expr);
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::ModulesActive))
            );
        });

        // (b)
        parse_dep(compat, "-std=c++20", true, &[], macro_src, |fe| {
            let site = dep_ref_at(fe, macro_src, "CALL_F(t)", "", RefRole::Expr);
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::MacroSite))
            );
        });

        // (c)
        parse_dep(compat, "-std=c++20", false, &[], plain_src, |fe| {
            let site = dep_ref_at(fe, plain_src, "f(t, 0)", "", RefRole::Expr);
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::Coverage(CoverageGap::KeysOff)))
            );
        });

        // (d)
        parse_dep(compat, "-std=c++20", true, &[], mvt_src, |fe| {
            let site = dep_ref_at(fe, mvt_src, "f(T{})", "", RefRole::Expr);
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::Coverage(CoverageGap::Uncovered {
                    kind: Uncovered::MemberVarTemplate
                })))
            );
        });

        // (e)
        parse_dep(compat, "-std=c++20", true, &[], open_group_src, |fe| {
            let site = dep_ref_at_nth(fe, open_group_src, "ok(T{})", 0, "", RefRole::Expr);
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::NoEvidence(N::Coverage(CoverageGap::OpenGroup { .. })))
                ),
                "compat={compat}: expected OpenGroup"
            );
        });
    }
}

// ---------------------------------------------------------------------------
// Adversarial cases
// ---------------------------------------------------------------------------

/// `[temp.point]`, `[temp.dep.candidate]/1`, `[basic.lookup.argdep]/3-4`:
/// a two-phase ADL candidate declared after the template definition is found at
/// end-of-unit and moving it away from its associated type refuses
/// `SelectedLost`.
#[test]
fn adv_candidate_after_template_two_phase() {
    let src = "\
namespace legacy {
template <class T>
int holder(T t) { return f(t); }
struct X {};
// CUT
int f(X) { return 3; }
}
int main() { return legacy::holder(legacy::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
            let site = dep_ref_at(fe, src, "f(t)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];

            // Verify `f(X)` declared after `holder` IS found in end-of-unit ADL.
            let spec_row = fe.ast.written_refs.specs_of(site).next().unwrap().1;
            let adl_set = fe.ast.written_refs.spec_adl_set(spec_row).unwrap();
            let orig_ns: Vec<NsRef> =
                adl_set.namespaces().iter().map(|&n| NsRef::Real(n)).collect();
            let lookup =
                kiln_ast::ns_lookup::NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE)
                    .unwrap();
            let f_name = DeclName::ident(fe.ast.symbols().intern("f"));
            let at_end =
                lookup.adl_lookup_at_end(fe.ast.tu, &orig_ns, adl_set.classes(), f_name).unwrap();
            assert!(!at_end.is_empty(), "compat={compat}: f(X) must be in end-of-unit ADL set");

            // Moving `f(X)` away from `X` loses the selection.
            let s_ref =
                cut_two(fe, src, op, "// CUT", SplitSide::Retained, SplitSide::Moved, "modern");
            assert!(matches!(
                dependent_site_admissible(&s_ref, site, TemplateIdObserver::CXX20),
                Err(R::SelectedLost { .. })
            ));
        });
    }
}

/// `[temp.point]`, `[temp.dep.candidate]/1`: a trailing-return signature call
/// with an ADL candidate declared after the template certifies under an
/// order-preserving in-place rename and refuses `SourceOrder` under a
/// cut-and-paste session whose candidate ends past the edit front.
#[test]
fn adv_signature_site_in_place_vs_cut_paste_source_order() {
    let src = "\
namespace dest {
// PASTE
}
namespace legacy {
struct X {};
template <class T>
auto holder(T t) -> decltype(f(t)) { return f(t); }
int f(X) { return 1; }
}
int main() { return legacy::holder(legacy::X{}); }
";
    let edited_rename = "\
namespace dest {
// PASTE
}
namespace fresh_sig {
struct X {};
template <class T>
auto holder(T t) -> decltype(f(t)) { return f(t); }
int f(X) { return 1; }
}
int main() { return fresh_sig::holder(fresh_sig::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
            let ast = fe.ast;
            let site = dep_ref_at(fe, src, "decltype(f(t))", "decltype(", RefRole::Expr);

            // In-place rename keeps source order -> answered Ok.
            let legacy_ns = ns(ast, &["legacy"]);
            let fresh_sym = ast.symbols().intern("fresh_sig");
            let target = [fresh_sym];
            let cf_rename =
                NsCounterfactual { rename_ns: &[(legacy_ns, &target)], ..NsCounterfactual::NONE };
            let s_rename = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_rename);
            assert!(
                dependent_site_admissible(&s_rename, site, TemplateIdObserver::CXX20).is_ok(),
                "compat={compat}: in-place rename should preserve source order"
            );

            // Cut-and-paste `holder` into `dest` puts `f(X)` past the edit front -> SourceOrder.
            let dest_ns = ns(ast, &["dest"]);
            let holder = ast
                .lookup_local(legacy_ns, DeclName::ident(ast.symbols().intern("holder")))
                .single()
                .unwrap();
            let paste = loc_in(fe, src, "// PASTE", "");
            let remove = [(NsRef::Real(legacy_ns), holder)];
            let add = [(NsRef::Real(dest_ns), holder)];
            let placements = [(holder, paste)];
            let cf_paste =
                NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };
            let s_paste = RequalSession::with_placements(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &cf_paste,
                &placements,
            )
            .unwrap();
            assert_eq!(
                dependent_site_admissible(&s_paste, site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::SourceOrder))
            );
        });
        assert_clang_matches(compat, "-std=c++20", "adv_sig_rename", src, edited_rename);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            src,
            "decltype(f(t))",
            "decltype(",
            edited_rename,
            "decltype(f(t))",
            "decltype(",
            RefRole::Expr,
        );
    }
}

/// `[temp.deduct.general]/8`, `[over.match.best]`, `[dcl.fct.def.delete]`:
/// losing a candidate from a failed SFINAE resolution (ambiguous or deleted)
/// can turn failure into success (`FailedResolutionNarrowed`).
#[test]
fn adv_loss_flips_failure_ambiguous_and_deleted() {
    let ambig = "\
namespace legacy {
struct X {};
int g(X, long) { return 1; }
}
namespace legacy::inner {
int g(legacy::X, char) { return 2; }
// CUT
template <class T>
auto pick(T t, int) -> decltype(g(t, 0), 1) { return 1; }
template <class T>
int pick(T, long) { return 9; }
}
int main() { return legacy::inner::pick(legacy::X{}, 0); }
";
    let deleted = "\
namespace legacy {
struct X {};
int g(X, long) { return 1; }
}
namespace legacy::inner {
int g(legacy::X, int) = delete;
// CUT
template <class T>
auto pick(T t, int) -> decltype(g(t, 0), 1) { return 1; }
template <class T>
int pick(T, long) { return 9; }
}
int main() { return legacy::inner::pick(legacy::X{}, 0); }
";
    for (tag, src) in [("ambig", ambig), ("deleted", deleted)] {
        for compat in [19u8, 22u8] {
            parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
                let site = dep_ref_at(fe, src, "g(t, 0)", "", RefRole::Expr);
                let op = openings_named(fe, "legacy")[1];
                let s_ref =
                    cut_two(fe, src, op, "// CUT", SplitSide::Retained, SplitSide::Moved, "modern");
                assert_eq!(
                    dependent_site_admissible(&s_ref, site, TemplateIdObserver::CXX20),
                    Err(R::NoEvidence(N::FailedResolutionNarrowed)),
                    "compat={compat} {tag}: expected FailedResolutionNarrowed"
                );

                // Identity session loses nothing -> Ok.
                let s_id = RequalSession::new(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                assert!(
                    dependent_site_admissible(&s_id, site, TemplateIdObserver::CXX20).is_ok(),
                    "compat={compat} {tag}: identity should be Ok"
                );
            });
        }
    }
}

/// `[expr.prim.req]`, `[temp.constr.atomic]`, `[temp.constr.decl]`,
/// `[basic.lookup.argdep]/3-4`: a `requires`-expression in a function body
/// refuses `UnrecordedRequirement`, whereas concept-body and requires-clause
/// requirements certify when invariant and refuse `AdlGained` or
/// `FailedResolutionNarrowed` when a failure row can flip to success.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers body refusal, clause/concept Ok, and three failure-row refusing twins with clang oracles"
)]
fn adv_requirement_in_body_vs_clause_and_concept() {
    let in_body = "\
namespace legacy {
struct X {};
template <class T>
int holder(T t) {
  if constexpr (requires { g(t); }) return 1;
  return 0;
}
}
int main() { return legacy::holder(legacy::X{}); }
";
    let in_clause_and_concept = "\
namespace legacy {
struct X {};
template <class T>
concept HasG = requires(T t) { g(t); };
template <class T> requires (requires(T t) { g(t); })
int constrained(T) { return 1; }
template <class T>
int constrained(T) { return 0; }
}
int main() {
  return (legacy::HasG<legacy::X> ? 1 : 0) + legacy::constrained(legacy::X{});
}
";
    let in_clause_and_concept_edited = "\
namespace modern {
struct X {};
template <class T>
concept HasG = requires(T t) { g(t); };
template <class T> requires (requires(T t) { g(t); })
int constrained(T) { return 1; }
template <class T>
int constrained(T) { return 0; }
}
int main() {
  return (modern::HasG<modern::X> ? 1 : 0) + modern::constrained(modern::X{});
}
";
    let clause_gain = "\
namespace modern { template <class U> int g(U, int) { return 1; } }
namespace legacy { struct X {}; }
namespace app {
  template <class T> requires (requires(T t) { g(t, 0); }) int holder(T) { return 1; }
  template <class T> int holder(T) { return 2; }
}
int main() { return app::holder(legacy::X{}); }
";
    let clause_gain_edited = "\
namespace modern { template <class U> int g(U, int) { return 1; } }
namespace modern { struct X {}; }
namespace app {
  template <class T> requires (requires(T t) { g(t, 0); }) int holder(T) { return 1; }
  template <class T> int holder(T) { return 2; }
}
int main() { return app::holder(modern::X{}); }
";
    let concept_gain = "\
namespace modern { template <class U> int g(U, int) { return 1; } }
namespace legacy { struct X {}; }
namespace app {
  template <class T> concept HasG = requires(T t) { g(t, 0); };
  template <class T> requires HasG<T> int holder(T) { return 1; }
  template <class T> int holder(T) { return 2; }
}
int main() { return app::holder(legacy::X{}); }
";
    let concept_gain_edited = "\
namespace modern { template <class U> int g(U, int) { return 1; } }
namespace modern { struct X {}; }
namespace app {
  template <class T> concept HasG = requires(T t) { g(t, 0); };
  template <class T> requires HasG<T> int holder(T) { return 1; }
  template <class T> int holder(T) { return 2; }
}
int main() { return app::holder(modern::X{}); }
";
    let req_narrow = "\
namespace legacy {
struct X {};
int g(X, long) { return 1; }
}
namespace legacy::inner {
int g(legacy::X, char) { return 2; }
// CUT
template <class T>
concept HasG = requires(T t) { g(t, 0); };
template <class T> requires HasG<T>
int via_concept(T) { return 1; }
template <class T>
int via_concept(T) { return 10; }
template <class T> requires (requires(T t) { g(t, 0); })
int via_clause(T) { return 2; }
template <class T>
int via_clause(T) { return 20; }
}
int main() {
  return legacy::inner::via_concept(legacy::X{}) + legacy::inner::via_clause(legacy::X{});
}
";
    let req_narrow_edited = "\
namespace legacy {
struct X {};
int g(X, long) { return 1; }
}
namespace legacy::inner {
int g(legacy::X, char) { return 2; }
}
namespace modern::inner {
template <class T>
concept HasG = requires(T t) { g(t, 0); };
template <class T> requires HasG<T>
int via_concept(T) { return 1; }
template <class T>
int via_concept(T) { return 10; }
template <class T> requires (requires(T t) { g(t, 0); })
int via_clause(T) { return 2; }
template <class T>
int via_clause(T) { return 20; }
}
int main() {
  return modern::inner::via_concept(legacy::X{}) + modern::inner::via_clause(legacy::X{});
}
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], in_body, |fe| {
            let site = dep_ref_at(fe, in_body, "g(t);", "", RefRole::Expr);
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::UnrecordedRequirement))
            );
        });

        parse_dep(compat, "-std=c++20", true, &[], in_clause_and_concept, |fe| {
            let concept_site =
                dep_ref_at_nth(fe, in_clause_and_concept, "g(t);", 0, "", RefRole::Expr);
            let clause_site =
                dep_ref_at_nth(fe, in_clause_and_concept, "g(t);", 1, "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = split_openings(fe, &[op], "modern");
            assert!(
                dependent_site_admissible(&session, concept_site, TemplateIdObserver::CXX20)
                    .is_ok(),
                "compat={compat}: concept body requirement should be certified"
            );
            assert!(
                dependent_site_admissible(&session, clause_site, TemplateIdObserver::CXX20).is_ok(),
                "compat={compat}: requires-clause requirement should be certified"
            );
        });
        assert_clang_matches(
            compat,
            "-std=c++20",
            "adv_req_clause_concept",
            in_clause_and_concept,
            in_clause_and_concept_edited,
        );
        for nth in [0usize, 1usize] {
            assert_edited_rows_preserved_nth(
                compat,
                "-std=c++20",
                (in_clause_and_concept, "g(t);", nth, ""),
                (in_clause_and_concept_edited, "g(t);", nth, ""),
                RefRole::Expr,
            );
        }

        // Refusing twin 1: requires-clause failure row gains an ADL candidate.
        parse_dep(compat, "-std=c++20", true, &[], clause_gain, |fe| {
            let site = dep_ref_at(fe, clause_gain, "g(t, 0);", "", RefRole::Expr);
            let legacy_ns = ns(fe.ast, &["legacy"]);
            let modern_sym = fe.ast.symbols().intern("modern");
            let target = [modern_sym];
            let cf =
                NsCounterfactual { rename_ns: &[(legacy_ns, &target)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::AdlGained { row: Some(DependentRow::Subst { .. }), .. })
                ),
                "compat={compat}: requires-clause failure row must refuse AdlGained on Subst row"
            );
        });
        if let (Some(orig), Some(edit)) = (
            clang_run(compat, "-std=c++20", "adv_req_clause_gain_orig", clause_gain),
            clang_run(compat, "-std=c++20", "adv_req_clause_gain_edit", clause_gain_edited),
        ) {
            assert_eq!(
                (orig, edit),
                (2, 1),
                "compat={compat}: requires-clause AdlGained should flip exit 2 -> 1"
            );
        }

        // Refusing twin 2: concept-body failure row gains an ADL candidate.
        parse_dep(compat, "-std=c++20", true, &[], concept_gain, |fe| {
            let site = dep_ref_at(fe, concept_gain, "g(t, 0);", "", RefRole::Expr);
            let legacy_ns = ns(fe.ast, &["legacy"]);
            let modern_sym = fe.ast.symbols().intern("modern");
            let target = [modern_sym];
            let cf =
                NsCounterfactual { rename_ns: &[(legacy_ns, &target)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::AdlGained { row: Some(DependentRow::Subst { .. }), .. })
                ),
                "compat={compat}: concept-body failure row must refuse AdlGained on Subst row"
            );
        });
        if let (Some(orig), Some(edit)) = (
            clang_run(compat, "-std=c++20", "adv_req_concept_gain_orig", concept_gain),
            clang_run(compat, "-std=c++20", "adv_req_concept_gain_edit", concept_gain_edited),
        ) {
            assert_eq!(
                (orig, edit),
                (2, 1),
                "compat={compat}: concept-body AdlGained should flip exit 2 -> 1"
            );
        }

        // Refusing twin 3: concept-body and requires-clause failure rows narrow.
        parse_dep(compat, "-std=c++20", true, &[], req_narrow, |fe| {
            let concept_site = dep_ref_at_nth(fe, req_narrow, "g(t, 0);", 0, "", RefRole::Expr);
            let clause_site = dep_ref_at_nth(fe, req_narrow, "g(t, 0);", 1, "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[1];
            let session = cut_two(
                fe,
                req_narrow,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            assert_eq!(
                dependent_site_admissible(&session, concept_site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::FailedResolutionNarrowed)),
                "compat={compat}: narrowed concept-body failure row must refuse"
            );
            assert_eq!(
                dependent_site_admissible(&session, clause_site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::FailedResolutionNarrowed)),
                "compat={compat}: narrowed requires-clause failure row must refuse"
            );
        });
        if let (Some(orig), Some(edit)) = (
            clang_run(compat, "-std=c++20", "adv_req_narrow_orig", req_narrow),
            clang_run(compat, "-std=c++20", "adv_req_narrow_edit", req_narrow_edited),
        ) {
            assert_eq!(
                (orig, edit),
                (30, 3),
                "compat={compat}: narrowed concept and clause failure rows should flip exit 30 -> 3"
            );
        }
    }
}

/// `[basic.lookup.argdep]/4.2`, `[namespace.memdef]/3`, `[temp.dep.candidate]/1`:
/// hidden friends of a moved class and class template specialization follow
/// their befriending class through ADL.
#[test]
fn adv_hidden_friend_and_class_template_spec_friend() {
    let src = "\
namespace legacy {
struct X {
  friend int hf(X) { return 3; }
};
template <class U>
struct Box {
  friend int bhf(Box) { return 4; }
};
}
template <class T>
int call_hf(T t) { return hf(t); }
template <class T>
int call_bhf(T t) { return bhf(t); }
int main() { return call_hf(legacy::X{}) + call_bhf(legacy::Box<int>{}); }
";
    let edited = "\
namespace modern {
struct X {
  friend int hf(X) { return 3; }
};
template <class U>
struct Box {
  friend int bhf(Box) { return 4; }
};
}
template <class T>
int call_hf(T t) { return hf(t); }
template <class T>
int call_bhf(T t) { return bhf(t); }
int main() { return call_hf(modern::X{}) + call_bhf(modern::Box<int>{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
            let hf_site = dep_ref_at(fe, src, "hf(t)", "", RefRole::Expr);
            let bhf_site = dep_ref_at(fe, src, "bhf(t)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = split_openings(fe, &[op], "modern");
            assert!(
                dependent_site_admissible(&session, hf_site, TemplateIdObserver::CXX20).is_ok()
            );
            assert!(
                dependent_site_admissible(&session, bhf_site, TemplateIdObserver::CXX20).is_ok()
            );
        });
        assert_clang_matches(compat, "-std=c++20", "adv_hf", src, edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            src,
            "hf(t)",
            "",
            edited,
            "hf(t)",
            "",
            RefRole::Expr,
        );
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            src,
            "bhf(t)",
            "",
            edited,
            "bhf(t)",
            "",
            RefRole::Expr,
        );
    }
}

/// `[basic.lookup.argdep]/3-4`, `[temp.dep.candidate]/1`, `[over.match.best]`:
/// renaming a namespace onto an existing namespace that already declares a
/// matching function template exposes a new ADL candidate (`AdlGained`).
#[test]
fn adv_type_moves_next_to_existing_function() {
    let src = "\
namespace modern {
template <class T>
int f(T) { return 2; }
}
namespace legacy {
struct X {};
int f(X) { return 1; }
}
template <class T>
int holder(T t) { return f(t); }
int main() { return holder(legacy::X{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
            let site = dep_ref_at(fe, src, "f(t)", "", RefRole::Expr);
            let legacy_ns = ns(fe.ast, &["legacy"]);
            let modern_sym = fe.ast.symbols().intern("modern");
            let path = [modern_sym];
            let cf =
                NsCounterfactual { rename_ns: &[(legacy_ns, &path)], ..NsCounterfactual::NONE };
            let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::AdlGained { row: Some(_), .. })
                ),
                "compat={compat}: expected AdlGained when X moves next to modern::f"
            );
        });
    }
}

/// `[basic.lookup.argdep]/3`, `[namespace.def.inline]`, `[temp.dep.candidate]/1`:
/// associated namespaces include enclosing and nested inline namespaces in both
/// directions; separating them refuses `SelectedLost`, while moving both
/// together certifies and preserves behavior.
#[test]
fn adv_inline_namespaces_both_directions() {
    // Direction A: X in inline namespace, candidate in enclosing namespace.
    let type_in_inline = "\
namespace legacy {
inline namespace v1 {
struct X {};
}
}
namespace legacy {
int f(v1::X) { return 1; }
}
template <class T>
int holder(T t) { return f(t); }
int main() { return holder(legacy::v1::X{}); }
";
    let type_in_inline_edited = "\
namespace modern {
inline namespace v1 {
struct X {};
}
}
namespace modern {
int f(v1::X) { return 1; }
}
template <class T>
int holder(T t) { return f(t); }
int main() { return holder(modern::v1::X{}); }
";
    // Direction B: X in enclosing namespace, candidate in inline namespace.
    let fn_in_inline = "\
namespace legacy {
struct X {};
}
namespace legacy {
inline namespace v1 {
int f(X) { return 2; }
}
}
template <class T>
int holder(T t) { return f(t); }
int main() { return holder(legacy::X{}); }
";
    let fn_in_inline_edited = "\
namespace modern {
struct X {};
}
namespace modern {
inline namespace v1 {
int f(X) { return 2; }
}
}
template <class T>
int holder(T t) { return f(t); }
int main() { return holder(modern::X{}); }
";
    for (tag, src, edited) in [
        ("type_in_inline", type_in_inline, type_in_inline_edited),
        ("fn_in_inline", fn_in_inline, fn_in_inline_edited),
    ] {
        for compat in [19u8, 22u8] {
            parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
                let site = dep_ref_at(fe, src, "f(t)", "", RefRole::Expr);
                let ops = openings_named(fe, "legacy");
                assert_eq!(ops.len(), 2);

                // Split separates X and f -> SelectedLost.
                let s_sep = split_openings(fe, &[ops[0]], "modern");
                assert!(
                    matches!(
                        dependent_site_admissible(&s_sep, site, TemplateIdObserver::CXX20),
                        Err(R::SelectedLost { .. })
                    ),
                    "compat={compat} {tag}: expected SelectedLost when inline split separates them"
                );

                // Kept together -> Ok.
                let s_tog = split_openings(fe, &[ops[0], ops[1]], "modern");
                assert!(
                    dependent_site_admissible(&s_tog, site, TemplateIdObserver::CXX20).is_ok(),
                    "compat={compat} {tag}: expected Ok when kept together"
                );
            });
            assert_clang_matches(compat, "-std=c++20", &format!("adv_inline_{tag}"), src, edited);
            assert_edited_rows_preserved(
                compat,
                "-std=c++20",
                src,
                "f(t)",
                "",
                edited,
                "f(t)",
                "",
                RefRole::Expr,
            );
        }
    }
}

/// `[namespace.udecl]`, `[basic.lookup.argdep]/3-4`, `[temp.dep.candidate]/1`:
/// a namespace-scope `using`-declaration moving with its holder keeps its
/// definition-set key; leaving it behind certifies when ADL still selects the
/// target, and refuses `SelectedLost` when selection depended on ordinary lookup.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers using-declaration moving, staying with ADL, and ordinary-only refusal with oracles"
)]
fn adv_using_declaration_moves_vs_stays() {
    let with_adl = "\
namespace impl {
struct X {};
int u(X) { return 5; }
}
namespace legacy {
using impl::u;
// CUT
template <class T>
int holder(T t) { return u(t); }
}
int main() { return legacy::holder(impl::X{}); }
";
    let with_adl_tog_edited = "\
namespace impl {
struct X {};
int u(X) { return 5; }
}
namespace modern {
using impl::u;
// CUT
template <class T>
int holder(T t) { return u(t); }
}
int main() { return modern::holder(impl::X{}); }
";
    let with_adl_stay_edited = "\
namespace impl {
struct X {};
int u(X) { return 5; }
}
namespace legacy {
using impl::u;
}
namespace modern {
template <class T>
int holder(T t) { return u(t); }
}
int main() { return modern::holder(impl::X{}); }
";
    let ord_only = "\
namespace impl {
int u(int) { return 6; }
}
namespace legacy {
using impl::u;
// CUT
template <class T>
int holder(T t) { return u(t); }
}
int main() { return legacy::holder(0); }
";
    for compat in [19u8, 22u8] {
        // Using-decl moves with holder (in-place rename) -> Ok, empty lost sets (same key).
        parse_dep(compat, "-std=c++20", true, &[], with_adl, |fe| {
            let site = dep_ref_at(fe, with_adl, "u(t)", "", RefRole::Expr);
            let legacy_ns = ns(fe.ast, &["legacy"]);
            let modern_sym = fe.ast.symbols().intern("modern");
            let path = [modern_sym];
            let cf =
                NsCounterfactual { rename_ns: &[(legacy_ns, &path)], ..NsCounterfactual::NONE };
            let s_tog = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let lost = dependent_site_admissible(&s_tog, site, TemplateIdObserver::CXX20).unwrap();
            assert!(lost.is_empty(), "compat={compat}: moving using-decl with holder keeps key");

            // Using-decl stays behind, ADL still selects impl::u -> Ok with Def lost.
            let op = openings_named(fe, "legacy")[0];
            let s_stay = cut_two(
                fe,
                with_adl,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            let lost_stay =
                dependent_site_admissible(&s_stay, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost_stay.definition.len(), 1);
        });
        assert_clang_matches(compat, "-std=c++20", "adv_udecl_tog", with_adl, with_adl_tog_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            with_adl,
            "u(t)",
            "",
            with_adl_tog_edited,
            "u(t)",
            "",
            RefRole::Expr,
        );
        assert_clang_matches(
            compat,
            "-std=c++20",
            "adv_udecl_stay",
            with_adl,
            with_adl_stay_edited,
        );
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            with_adl,
            "u(t)",
            "",
            with_adl_stay_edited,
            "u(t)",
            "",
            RefRole::Expr,
        );

        // Ordinary-only selection when using-decl stays behind -> SelectedLost.
        parse_dep(compat, "-std=c++20", true, &[], ord_only, |fe| {
            let site = dep_ref_at(fe, ord_only, "u(t)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let s_stay = cut_two(
                fe,
                ord_only,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            assert!(
                matches!(
                    dependent_site_admissible(&s_stay, site, TemplateIdObserver::CXX20),
                    Err(R::SelectedLost { .. })
                ),
                "compat={compat}: Ordinary-only selection must refuse SelectedLost"
            );
        });
    }
}

/// `[namespace.udir]/2`, `[basic.lookup.unqual]`, `[basic.scope.scope]/4`:
/// a namespace-scope `using`-directive exposed after moving refuses `Gained`,
/// a sibling block-scope `using`-directive is out of scope and certifies, and
/// a block-scope declaration of the callee name refuses `NoEvidence`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers namespace-scope directive, sibling block directive with oracle, and local decl"
)]
fn adv_namespace_scope_using_directive_and_block_scope_edges() {
    let ns_udir = "\
namespace extra {
template <class T>
int f(T, int) { return 9; }
}
using namespace extra;
namespace legacy {
struct X {};
int f(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) { return f(t, 0); }
}
int main() { return legacy::holder(legacy::X{}); }
";
    let sibling_block = "\
namespace legacy::util {
template <class T>
int f(T, int) { return 9; }
}
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
// CUT
template <class T>
int holder(T t) {
  { using namespace util; }
  return f(t, 0);
}
}
int main() { return legacy::inner::holder(legacy::inner::X{}); }
";
    let sibling_block_edited = "\
namespace legacy::util {
template <class T>
int f(T, int) { return 9; }
}
namespace legacy::inner {
struct X {};
int f(X, long) { return 1; }
}
namespace modern::inner {
template <class T>
int holder(T t) {
  { using namespace legacy::util; }
  return f(t, 0);
}
}
int main() { return modern::inner::holder(legacy::inner::X{}); }
";
    let local_decl = "\
namespace legacy {
struct X {};
int f(X, long) { return 1; }
template <class T>
int holder(T t) {
  int f(X, int);
  int f(X, long);
  return f(t, 0);
}
}
int main() { return 0; }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], ns_udir, |fe| {
            let site = dep_ref_at(fe, ns_udir, "f(t, 0)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session =
                cut_two(fe, ns_udir, op, "// CUT", SplitSide::Retained, SplitSide::Moved, "modern");
            assert!(matches!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                Err(R::Gained { .. })
            ));
        });

        parse_dep(compat, "-std=c++20", true, &[], sibling_block, |fe| {
            let site = dep_ref_at(fe, sibling_block, "f(t, 0)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[1];
            let session = cut_two(
                fe,
                sibling_block,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            assert!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).is_ok(),
                "compat={compat}: sibling block directive must not be visible"
            );
        });
        assert_clang_matches(
            compat,
            "-std=c++20",
            "adv_sibling_block",
            sibling_block,
            sibling_block_edited,
        );
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            sibling_block,
            "f(t, 0)",
            "",
            sibling_block_edited,
            "f(t, 0)",
            "",
            RefRole::Expr,
        );

        parse_dep(compat, "-std=c++20", true, &[], local_decl, |fe| {
            let site = dep_ref_at(fe, local_decl, "f(t, 0)", "", RefRole::Expr);
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::NoEvidence(_))
                ),
                "compat={compat}: block-scope declaration of name must refuse NoEvidence"
            );
        });
    }
}

/// `[over.match.oper]/3.2`, `[over.match.oper]/3.4`, `[over.match.built]`,
/// `[basic.lookup.argdep]/3`: C++20 spaceship rewrite + built-in `<` and member
/// `operator+` certify when non-member losses do not drop the selection and
/// refuse `Gained` when a new non-member operator enters scope.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers spaceship/built-in and member operator Ok cases with oracles plus gained refusal"
)]
fn adv_operators_spaceship_builtin_and_member() {
    let spaceship = "\
namespace std {
struct strong_ordering {
  int v;
  static const strong_ordering less;
  static const strong_ordering equal;
  static const strong_ordering greater;
  friend constexpr bool operator<(strong_ordering o, int) { return o.v < 0; }
};
inline constexpr strong_ordering strong_ordering::less{-1};
inline constexpr strong_ordering strong_ordering::equal{0};
inline constexpr strong_ordering strong_ordering::greater{1};
}
namespace legacy {
struct X { int v; };
std::strong_ordering operator<=>(X a, X b) {
  return a.v < b.v ? std::strong_ordering::less : std::strong_ordering::equal;
}
// CUT
template <class T>
bool lt(T a, T b) { return a < b; }
}
int main() { return (legacy::lt(legacy::X{1}, legacy::X{2}) && legacy::lt(1, 2)) ? 0 : 1; }
";
    let spaceship_edited = "\
namespace std {
struct strong_ordering {
  int v;
  static const strong_ordering less;
  static const strong_ordering equal;
  static const strong_ordering greater;
  friend constexpr bool operator<(strong_ordering o, int) { return o.v < 0; }
};
inline constexpr strong_ordering strong_ordering::less{-1};
inline constexpr strong_ordering strong_ordering::equal{0};
inline constexpr strong_ordering strong_ordering::greater{1};
}
namespace legacy {
struct X { int v; };
std::strong_ordering operator<=>(X a, X b) {
  return a.v < b.v ? std::strong_ordering::less : std::strong_ordering::equal;
}
}
namespace modern {
template <class T>
bool lt(T a, T b) { return a < b; }
}
int main() { return (modern::lt(legacy::X{1}, legacy::X{2}) && modern::lt(1, 2)) ? 0 : 1; }
";
    let member_op = "\
namespace legacy {
struct M {
  int v;
  int operator+(int x) const { return v + x; }
};
struct Other {};
int operator+(Other, int) { return 0; }
// CUT
template <class T>
int add(T a, int b) { return a + b; }
}
int main() { return legacy::add(legacy::M{2}, 3); }
";
    let member_op_edited = "\
namespace legacy {
struct M {
  int v;
  int operator+(int x) const { return v + x; }
};
struct Other {};
int operator+(Other, int) { return 0; }
}
namespace modern {
template <class T>
int add(T a, int b) { return a + b; }
}
int main() { return modern::add(legacy::M{2}, 3); }
";
    let member_op_gained =
        format!("template <class T> int operator+(T, long) {{ return 99; }}\n{member_op}");
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], spaceship, |fe| {
            let site = dep_ref_at(fe, spaceship, "a < b", "a ", RefRole::Operator);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                spaceship,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            // Both `X` (via `operator<=>` ADL) and `int` (`SPEC_BUILTIN`) stay valid.
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.definition.len(), 1);
            assert!(lost.adl.is_empty());
        });
        assert_clang_matches(compat, "-std=c++20", "adv_spaceship", spaceship, spaceship_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            spaceship,
            "a < b",
            "a ",
            spaceship_edited,
            "a < b",
            "a ",
            RefRole::Operator,
        );

        parse_dep(compat, "-std=c++20", true, &[], member_op, |fe| {
            let site = dep_ref_at(fe, member_op, "a + b", "a ", RefRole::Operator);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                member_op,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            // Member `operator+` selected while non-member `operator+(Other, int)` lost -> Ok.
            let lost =
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.definition.len(), 1);
        });
        assert_clang_matches(compat, "-std=c++20", "adv_member_op", member_op, member_op_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            member_op,
            "a + b",
            "a ",
            member_op_edited,
            "a + b",
            "a ",
            RefRole::Operator,
        );

        parse_dep(compat, "-std=c++20", true, &[], &member_op_gained, |fe| {
            let site = dep_ref_at(fe, &member_op_gained, "a + b", "a ", RefRole::Operator);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                &member_op_gained,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            assert!(matches!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                Err(R::Gained { .. })
            ));
        });
    }
}

/// `[temp.variadic]`, `[expr.prim.fold]`, `[basic.lookup.argdep]/3`: every pack
/// element's recorded row is checked, so losing the ADL target for any pack
/// element refuses `SelectedLost`.
#[test]
fn adv_pack_fold_selected_lost() {
    let src = "\
namespace ns1 {
struct A {};
int hf(A) { return 1; }
}
namespace ns2 {
struct B {};
// CUT
int hf(B) { return 2; }
}
template <class... Ts>
int sum(Ts... ts) { return (hf(ts) + ...); }
int main() { return sum(ns1::A{}, ns2::B{}); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
            let site = dep_ref_at(fe, src, "hf(ts)", "", RefRole::Expr);
            let op = openings_named(fe, "ns2")[0];
            let session =
                cut_two(fe, src, op, "// CUT", SplitSide::Retained, SplitSide::Moved, "modern");
            assert!(
                matches!(
                    dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                    Err(R::SelectedLost { .. })
                ),
                "compat={compat}: pack fold losing ns2::hf must refuse SelectedLost"
            );
        });
    }
}

/// `[temp.param]`, `[temp.deduct.general]/8`: default template arguments are
/// spliced patterns in selection coverage, so both resolved and failed forms
/// fail closed with `Uncovered::SplicedPattern`.
#[test]
fn adv_default_template_argument_resolved_and_failed() {
    let resolved = "\
namespace legacy {
struct X {};
int g(X) { return 1; }
// CUT
template <class T, class = decltype(g(T{}))>
int holder() { return 1; }
}
int main() { return legacy::holder<legacy::X>(); }
";
    let failed = "\
namespace legacy {
struct X {};
int g(X, long) { return 1; }
}
namespace legacy::inner {
int g(legacy::X, char) { return 2; }
// CUT
template <class T, class = decltype(g(T{}, 0))>
int holder(int) { return 1; }
template <class T>
int holder(long) { return 2; }
}
int main() { return legacy::inner::holder<legacy::X>(0); }
";
    for compat in [19u8, 22u8] {
        // Template parameter default arguments are spliced patterns in
        // selection coverage (WP-5165), so both resolved and failed forms fail
        // closed at the coverage gate with `Uncovered::SplicedPattern`.
        parse_dep(compat, "-std=c++20", true, &[], resolved, |fe| {
            let site = dep_ref_at(fe, resolved, "g(T{})", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session = cut_two(
                fe,
                resolved,
                op,
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
            );
            assert_eq!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::Coverage(CoverageGap::Uncovered {
                    kind: Uncovered::SplicedPattern
                })))
            );
        });

        parse_dep(compat, "-std=c++20", true, &[], failed, |fe| {
            let site = dep_ref_at(fe, failed, "g(T{}, 0)", "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[1];
            let session =
                cut_two(fe, failed, op, "// CUT", SplitSide::Retained, SplitSide::Moved, "modern");
            assert_eq!(
                dependent_site_admissible(&session, site, TemplateIdObserver::CXX20),
                Err(R::NoEvidence(N::Coverage(CoverageGap::Uncovered {
                    kind: Uncovered::SplicedPattern
                })))
            );
        });
    }
}

/// `[basic.lookup.argdep]/1`, `[temp.dep.candidate]/1`, `[basic.lookup.unqual]`:
/// a parenthesized callee `(f)(t)` disables ADL (`AllInstantiations` when moved
/// together, `SelectedLost` when separated from `f`); qualified, member, and
/// class-scope sites refuse `NotASite`.
#[test]
fn adv_reach_parenthesized_none_and_not_a_site() {
    let paren = "\
namespace legacy {
struct X {};
int f(X) { return 1; }
int f(int) { return 2; }
// CUT
template <class T>
int holder(T t) { return (f)(t); }
}
int main() { return legacy::holder(legacy::X{}); }
";
    let paren_edited = "\
namespace modern {
struct X {};
int f(X) { return 1; }
int f(int) { return 2; }
// CUT
template <class T>
int holder(T t) { return (f)(t); }
}
int main() { return modern::holder(modern::X{}); }
";
    let not_sites = "\
namespace legacy {
template <class T>
struct C {
  void m(T) {}
  void run(T t) {
    T::f(t);
    t.f();
    m(t);
  }
};
}
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], paren, |fe| {
            let site = dep_ref_at(fe, paren, "(f)(t)", "(", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];

            // Moving everything together: `AllInstantiations` (reach `None`).
            let s_tog = split_openings(fe, &[op], "modern");
            let lost = dependent_site_admissible(&s_tog, site, TemplateIdObserver::CXX20).unwrap();
            assert_eq!(lost.adl_scope, AdlScope::AllInstantiations);
            assert!(lost.is_empty());

            // Moving `holder` away from `f`: ADL is disabled by `(f)`, so `SelectedLost`.
            let s_sep =
                cut_two(fe, paren, op, "// CUT", SplitSide::Retained, SplitSide::Moved, "modern");
            assert!(matches!(
                dependent_site_admissible(&s_sep, site, TemplateIdObserver::CXX20),
                Err(R::SelectedLost { .. })
            ));
        });
        assert_clang_matches(compat, "-std=c++20", "adv_paren_tog", paren, paren_edited);
        assert_edited_rows_preserved(
            compat,
            "-std=c++20",
            paren,
            "(f)(t)",
            "(",
            paren_edited,
            "(f)(t)",
            "(",
            RefRole::Expr,
        );

        parse_dep(compat, "-std=c++20", true, &[], not_sites, |fe| {
            let s =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let qual = dep_ref_at(fe, not_sites, "T::f(t)", "T::", RefRole::Expr);
            let mem = dep_ref_at(fe, not_sites, "t.f()", "t.", RefRole::Member);
            let cls_m = ref_at(fe, loc_in(fe, not_sites, "m(t);", ""), RefRole::Expr);
            for site in [qual, mem, cls_m] {
                assert_eq!(
                    dependent_site_admissible(&s, site, TemplateIdObserver::CXX20),
                    Err(R::NoEvidence(N::NotASite)),
                    "compat={compat}: expected NotASite"
                );
            }
        });
    }
}

/// `[temp.constr.decl]`, `[temp.names]/3`, `[basic.lookup.unqual]`: precedence
/// across twin members is deterministic, returning definition-set `Gained`
/// identically from either member even when template-id basis and selection
/// loss also occur.
#[test]
fn adv_determinism_precedence_across_group_members() {
    // Both a definition-set `Gained` (global `ok`) AND a `TemplateIdBasis`
    // failure (C++17) AND a `SelectedLost` (ADL not applicable on `int`) occur:
    // definition-set `Gained` must win identically from both twin members.
    let src = "\
template <class U, class T>
constexpr bool ok(T) { return false; }
namespace legacy {
template <class U>
constexpr bool ok(int) { return true; }
// CUT
template <class T> requires (ok<T>(T{}))
int holder(T);
template <class T> requires (ok<T>(T{}))
int holder(T) { return 1; }
}
int main() { return legacy::holder(0); }
";
    for compat in [19u8, 22u8] {
        parse_dep(compat, "-std=c++20", true, &[], src, |fe| {
            let m0 = dep_ref_at_nth(fe, src, "ok<T>(T{})", 0, "", RefRole::Expr);
            let m1 = dep_ref_at_nth(fe, src, "ok<T>(T{})", 1, "", RefRole::Expr);
            let op = openings_named(fe, "legacy")[0];
            let session =
                cut_two(fe, src, op, "// CUT", SplitSide::Retained, SplitSide::Moved, "modern");
            let r0 = dependent_site_admissible(&session, m0, TemplateIdObserver::CXX17);
            let r1 = dependent_site_admissible(&session, m1, TemplateIdObserver::CXX17);
            assert!(
                matches!(r0, Err(R::Gained { member, .. }) if member == m0),
                "compat={compat}: expected Gained on first source-order member, got {r0:?}"
            );
            assert_eq!(r0, r1, "compat={compat}: refusal must be identical from every member");
        });
    }
}
