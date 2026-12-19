//! A unit parsed with its namespace layout declined (`FrontEndOptions::ns_layout`
//! off, spec/ast.md §4.3.1 "Declined layout", WP-5457): every namespace view
//! and every driver query built on it refuses with its type's dedicated
//! `LayoutNotRecorded`, before any evidence is read; the recording tables
//! are the same as with the layout; the unit records no layout.

#![forbid(unsafe_code)]

mod scratch;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{
    NamespaceLookupAt, NsCounterfactual, NsRef, NsViewError, SplitDirectivePair,
    SplitOpeningIndependence, SplitSegment, SplitSide, SyntheticUsing, lookup_in_namespace,
    ns_closure, ns_rename_merges, resolve_ns_path,
};
use kiln_ast::written_refs::{FormedType, WrittenRefId};
use kiln_ast::{Ast, DeclId, FriendView};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    DependentRespellRefusal, DependentRespellSpelling, DependentSiteRefusal, ForwarderReason,
    ForwarderRefusal, MemberDeclaratorForm, MovedDeclarations, NamespaceIntroductionsError,
    NoKeyReason, OpeningWrapSegment, PlacementOptions, RequalReason, RequalSession,
    SplitSegmentRefusal, TemplateIdObserver, TemplateIdParseRefusal, UsingDeclReason,
    UsingDirectiveWitnessIndex, dependent_site_admissible, dependent_site_respell_admissible,
    forwarder_admissible, namespace_introductions, placement_certificate, projected_respell_target,
    requal_admissible, respell_admissible, respell_admissible_projected,
    respell_admissible_written, respell_member_declarator_admissible,
    respell_member_declarator_in_place, respell_namespace_declarator_admissible,
    respell_namespace_declarator_in_place, respell_out_of_line_in_place,
    respell_stringized_argument_admissible, stringized_argument_certificate,
    template_id_parse_admissible, using_decl_admissible, written_ref_keys,
};
use kiln_pp::PpRecordScope;
use scratch::scratch;

/// Namespaces, a using-directive, qualified and unqualified uses, a
/// dependent call, a member defined out of line, an elaborated tag and a
/// macro: something for every entry to look at.
const SRC: &str = "\
#define TWICE(x) ((x) + (x))
namespace a {
namespace b { struct S { int m(); }; int f(S); }
using namespace b;
int g();
}
int a::b::S::m() { return 1; }
namespace c {
using namespace a;
int use = f(a::b::S{}) + TWICE(a::g());
struct a::b::S *p;
}
template<class T> int t(T x) { return f(x); }
int u = a::g();
";

/// The entries the table runs (see [`entries`]).
const ENTRIES: usize = 71;

/// The options of a tool's judging parse, with the layout recorded or
/// declined.
fn options(ns_layout: bool) -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.written_refs = true;
    o.written_ref_keys = true;
    o.decl_extents = true;
    o.pp_record = true;
    o.pp_record_scope = PpRecordScope::Full;
    o.record_lookups = true;
    o.ns_layout = ns_layout;
    o
}

fn parse_with<T: Send>(
    path: &Path,
    opts: FrontEndOptions,
    words: &[&str],
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let mut args: Vec<String> = ["-std=c++20", "-fsyntax-only"].map(str::to_owned).to_vec();
    args.extend(words.iter().map(|w| (*w).to_owned()));
    args.push(path.to_str().unwrap().to_owned());
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{:?} in {}", report.first_error, path.display());
    report.value.expect("no translation unit")
}

fn parse<T: Send>(
    name: &str,
    src: &str,
    ns_layout: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let dir = scratch(name);
    let path = dir.join("unit.cpp");
    std::fs::write(&path, src).unwrap();
    parse_with(&path, options(ns_layout), &[], check)
}

fn ns(ast: &Ast, path: &[&str]) -> DeclId {
    let mut scope = ast.tu;
    for part in path {
        let name = DeclName::ident(ast.symbols().get(part).unwrap());
        let d = ast.lookup.lookup_local(ast.primary_context(scope), name).iter().next().unwrap();
        scope = d;
    }
    scope
}

/// The written row of `name` in `phrase`: the row that starts there, else
/// the first whose range holds it.
fn row(fe: &FrontEnd<'_, '_>, src: &str, phrase: &str, name: &str) -> WrittenRefId {
    let at = u32::try_from(src.find(phrase).unwrap() + phrase.find(name).unwrap()).unwrap();
    let file = fe.main_file.unwrap();
    let span = |r: &kiln_ast::written_refs::WrittenRef| {
        let lo = fe.sm.offset_of(fe.sm.expansion_loc(r.range.lo))?;
        let hi = fe.sm.offset_of(fe.sm.expansion_loc(r.range.hi))?;
        (lo.0 == file).then_some((lo.1, hi.1))
    };
    let refs = &fe.ast.written_refs;
    refs.iter()
        .find(|(_, r)| span(r).is_some_and(|(lo, _)| lo == at))
        .or_else(|| refs.iter().find(|(_, r)| span(r).is_some_and(|(lo, hi)| lo <= at && at < hi)))
        .unwrap_or_else(|| panic!("no row at {name:?} in {phrase:?}"))
        .0
}

fn first_of(ast: &Ast, kind: DeclKind) -> DeclId {
    ast.decls.ids().find(|&d| ast.decls.get(d).kind() == kind).unwrap()
}

/// One entry's verdict: whether it returned its type's dedicated refusal,
/// and what it returned.
type Verdict = (&'static str, bool, String);

/// Runs `$e`, a `Result`, and records whether it matched `$pat`; a panic
/// is a verdict too.
macro_rules! res {
    ($out:ident, $name:expr, $e:expr, $pat:pat) => {{
        let got = catch_unwind(AssertUnwindSafe(|| {
            let v = $e;
            let text = match &v {
                Ok(_) => "Ok(..)".to_owned(),
                Err(e) => format!("Err({e:?})"),
            };
            (matches!(v, $pat), text)
        }));
        let (ok, text) = got.unwrap_or_else(|_| (false, "panicked".to_owned()));
        $out.push(($name, ok, text));
    }};
}

/// [`res!`] for a value that is not a `Result`.
macro_rules! val {
    ($out:ident, $name:expr, $e:expr, $ok:expr) => {{
        let got = catch_unwind(AssertUnwindSafe(|| {
            let v = $e;
            let text = format!("{v:?}");
            (($ok)(&v), text)
        }));
        let (ok, text) = got.unwrap_or_else(|_| (false, "panicked".to_owned()));
        $out.push(($name, ok, text));
    }};
}

/// Every pub entry that reads the namespace layout, each with arguments
/// that would refuse for another reason, or answer, if the entry did not
/// check for a declined layout first: the `kiln_ast` views (free functions
/// and the `NamespaceLookupAt` and `FriendView` constructors; their
/// methods need a view, which a declined unit never builds), the checked
/// macro-state accessor, and the driver's queries. The driver's inner
/// macro-state reads go through the checked accessor and refuse a declined
/// unit too, so each driver entry here gets arguments that reach another
/// refusal before any macro-state read: without its own up-front check it
/// would not answer `LayoutNotRecorded`.
#[allow(clippy::too_many_lines, reason = "one line per entry")]
fn entries(fe: &FrontEnd<'_, '_>) -> Vec<Verdict> {
    use NsViewError::LayoutNotRecorded as NV;
    use RequalReason::LayoutNotRecorded as RR;

    let (ast, sm) = (fe.ast, fe.sm);
    let pp = fe.pp.record().unwrap();
    let file = fe.main_file.unwrap();
    let names = ast.symbols();
    let tu = NsRef::Real(ast.tu);
    let (a, b) = (ns(ast, &["a"]), ns(ast, &["a", "b"]));
    let directive = first_of(ast, DeclKind::UsingDirective);
    let g_name = DeclName::ident(names.get("g").unwrap());
    let fresh = names.intern("fresh");
    let path_ab = [names.get("a").unwrap(), names.get("b").unwrap()];
    let qualified = row(fe, SRC, "a::b::S{}", "S");
    let call = row(fe, SRC, "f(a::b", "f");
    let dependent = row(fe, SRC, "f(x)", "f");
    let declarator = row(fe, SRC, "S::m()", "m");
    let at = sm.loc(file, u32::try_from(SRC.find("int use").unwrap()).unwrap());
    let cf = NsCounterfactual::NONE;
    let opts = PlacementOptions::default();
    let segment = SplitSegment { opening: a, start: None, end: None, side: SplitSide::Moved };
    let wrap = OpeningWrapSegment { opening: a, start: None, end: None, side: SplitSide::Moved };
    let pair =
        SplitDirectivePair { retained_directive: directive, retained: &path_ab, guard: None };
    let openings: HashSet<DeclId> = [a].into();
    let synthetic = SyntheticUsing {
        file,
        offset: u32::try_from(SRC.find("int u").unwrap()).unwrap(),
        scope: tu,
        qualifier: &path_ab,
        name: DeclName::ident(names.get("f").unwrap()),
    };
    let seg_refusal = |r: &Result<_, SplitSegmentRefusal>| {
        matches!(
            r,
            Err(SplitSegmentRefusal {
                segment: None,
                opening: None,
                boundary: None,
                decl: None,
                reason: RR
            })
        )
    };
    let mut out: Vec<Verdict> = Vec::new();

    // kiln_ast: the free views and the constructors of the positional view.
    let twice = names.get("TWICE").unwrap();
    res!(out, "Ast::macro_state_at_checked", ast.macro_state_at_checked(twice, at), Err(NV));
    res!(out, "lookup_in_namespace", lookup_in_namespace(ast, tu, g_name, &cf), Err(NV));
    res!(out, "resolve_ns_path", resolve_ns_path(ast, &cf, tu, &path_ab), Err(NV));
    res!(out, "ns_closure", ns_closure(ast, NsRef::Real(a), &cf), Err(NV));
    res!(out, "ns_rename_merges", ns_rename_merges(ast, &cf), Err(NV));
    res!(out, "NamespaceLookupAt::new", NamespaceLookupAt::new(ast, sm, &cf), Err(NV));
    res!(
        out,
        "NamespaceLookupAt::with_placements",
        NamespaceLookupAt::with_placements(ast, sm, &cf, &[]),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::before_synthetic_usings",
        NamespaceLookupAt::before_synthetic_usings(ast, sm, &cf, &[]),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::with_opening_split",
        NamespaceLookupAt::with_opening_split(ast, sm, &openings, fresh, &[]),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::with_split_segments",
        NamespaceLookupAt::with_split_segments(ast, sm, &[segment], fresh, &[]),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::with_rooted_split_segments",
        NamespaceLookupAt::with_rooted_split_segments(ast, sm, None, &[segment], fresh, &[]),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::with_respelled_split_segments",
        NamespaceLookupAt::with_respelled_split_segments(
            ast,
            sm,
            None,
            &[segment],
            fresh,
            &[],
            &[]
        ),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::with_split_directive_pair",
        NamespaceLookupAt::with_split_directive_pair(ast, sm, &[segment], fresh, &[], pair),
        Err(NV)
    );
    // No pair: the view's own check comes before the empty-pairs refusal.
    res!(
        out,
        "NamespaceLookupAt::with_split_directive_pairs",
        NamespaceLookupAt::with_split_directive_pairs(ast, sm, &[segment], fresh, &[], &[]),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::with_split_directive_pairs_and_stubs",
        NamespaceLookupAt::with_split_directive_pairs_and_stubs(
            ast,
            sm,
            &[segment],
            fresh,
            &[],
            &[],
            &[]
        ),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::with_respelled_split_directive_pairs",
        NamespaceLookupAt::with_respelled_split_directive_pairs(
            ast,
            sm,
            &[segment],
            fresh,
            &[],
            &[],
            &[]
        ),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::with_respelled_split_directive_pairs_and_stubs",
        NamespaceLookupAt::with_respelled_split_directive_pairs_and_stubs(
            ast,
            sm,
            &[segment],
            fresh,
            &[],
            &[],
            &[],
            &[]
        ),
        Err(NV)
    );
    res!(
        out,
        "NamespaceLookupAt::lookup_split_namespace_at",
        NamespaceLookupAt::lookup_split_namespace_at(
            ast,
            sm,
            &[segment],
            fresh,
            &[],
            (at, ast.tu),
            (&path_ab, false)
        ),
        Err(NV)
    );
    res!(out, "FriendView::new", FriendView::new(ast, &cf), Err(NV));

    // kiln_driver: the session constructors.
    res!(
        out,
        "RequalSession::with_placements",
        RequalSession::with_placements(ast, sm, pp, &cf, &[]),
        Err(RR)
    );
    res!(
        out,
        "RequalSession::with_placements_options",
        RequalSession::with_placements_options(ast, sm, pp, &cf, &[], &opts),
        Err(RR)
    );
    res!(
        out,
        "RequalSession::with_retained_openings",
        RequalSession::with_retained_openings(ast, sm, pp, &[directive], fresh, &[]),
        Err(RR)
    );
    res!(
        out,
        "RequalSession::with_retained_openings_options",
        RequalSession::with_retained_openings_options(ast, sm, pp, &[directive], fresh, &[], &opts),
        Err(RR)
    );
    let splits: Vec<(&'static str, Result<RequalSession<'_, '_>, SplitSegmentRefusal>)> = vec![
        (
            "RequalSession::with_split_segments",
            RequalSession::with_split_segments(ast, sm, pp, &[a], &[wrap], fresh, &[]),
        ),
        (
            "RequalSession::with_split_segments_options",
            RequalSession::with_split_segments_options(
                ast,
                sm,
                pp,
                &[a],
                &[wrap],
                fresh,
                &[],
                &opts,
            ),
        ),
        (
            "RequalSession::with_nested_split_segments",
            RequalSession::with_nested_split_segments(ast, sm, pp, a, &[b], &[wrap], fresh, &[]),
        ),
        (
            "RequalSession::with_nested_split_segments_options",
            RequalSession::with_nested_split_segments_options(
                ast,
                sm,
                pp,
                a,
                &[b],
                &[wrap],
                fresh,
                &[],
                &opts,
            ),
        ),
        (
            "RequalSession::with_split_directive_pair",
            RequalSession::with_split_directive_pair(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                pair,
            ),
        ),
        (
            "RequalSession::with_split_directive_pair_options",
            RequalSession::with_split_directive_pair_options(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                pair,
                &opts,
            ),
        ),
        (
            "RequalSession::with_split_directive_pairs",
            RequalSession::with_split_directive_pairs(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                &[],
            ),
        ),
        (
            "RequalSession::with_split_directive_pairs_options",
            RequalSession::with_split_directive_pairs_options(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                &[],
                &opts,
            ),
        ),
        (
            "RequalSession::with_split_directive_pairs_and_stubs",
            RequalSession::with_split_directive_pairs_and_stubs(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                &[],
                &[],
            ),
        ),
        (
            "RequalSession::with_split_directive_pairs_and_stubs_options",
            RequalSession::with_split_directive_pairs_and_stubs_options(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                (&[], &[]),
                &opts,
            ),
        ),
        (
            "RequalSession::with_respelled_split_segments",
            RequalSession::with_respelled_split_segments(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                &[],
                &opts,
            ),
        ),
        (
            "RequalSession::with_respelled_split_directive_pairs",
            RequalSession::with_respelled_split_directive_pairs(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                &[],
                &[],
                &opts,
            ),
        ),
        (
            "RequalSession::with_respelled_split_directive_pairs_and_stubs",
            RequalSession::with_respelled_split_directive_pairs_and_stubs(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                (&[], &[]),
                &[],
            ),
        ),
        (
            "RequalSession::with_respelled_split_directive_pairs_and_stubs_options",
            RequalSession::with_respelled_split_directive_pairs_and_stubs_options(
                ast,
                sm,
                pp,
                (&[a], &[wrap]),
                fresh,
                &[],
                (&[], &[]),
                &[],
                &opts,
            ),
        ),
        (
            "RequalSession::with_forwarders",
            RequalSession::new(ast, sm, pp, &cf).with_forwarders(&[synthetic]).map_err(
                |ForwarderRefusal { index, reason }| {
                    // Fold into the split refusal's shape for the table.
                    let reason = if index == 0 && reason == ForwarderReason::LayoutNotRecorded {
                        RR
                    } else {
                        RequalReason::NoEvidence
                    };
                    SplitSegmentRefusal {
                        segment: None,
                        opening: None,
                        boundary: None,
                        decl: None,
                        reason,
                    }
                },
            ),
        ),
    ];
    for (name, r) in splits {
        let ok = seg_refusal(&r);
        let text = match &r {
            Ok(_) => "Ok(..)".to_owned(),
            Err(e) => format!("Err({e:?})"),
        };
        out.push((name, ok, text));
    }

    // kiln_driver: the queries of a session, which [`RequalSession::new`]
    // still builds.
    let s = RequalSession::new(ast, sm, pp, &cf);
    let s = &s;
    res!(out, "RequalSession::header_site", s.header_site(at), Err(RR));
    res!(
        out,
        "RequalSession::split_nominee_emptiness",
        s.split_nominee_emptiness(directive),
        Err(RR)
    );
    res!(out, "RequalSession::split_retained_emptiness", s.split_retained_emptiness(b), Err(RR));
    res!(out, "RequalSession::split_retained_proof_walks", s.split_retained_proof_walks(), Err(RR));
    res!(
        out,
        "RequalSession::retained_namespace_lookup",
        s.retained_namespace_lookup(call),
        Err(RR)
    );
    val!(
        out,
        "RequalSession::split_directive_pair_independence",
        s.split_directive_pair_independence(&[a], &[call]),
        |v: &SplitOpeningIndependence| matches!(v, SplitOpeningIndependence::LayoutNotRecorded)
    );
    val!(
        out,
        "RequalSession::check_kept_qualified_refs_in_file",
        s.check_kept_qualified_refs_in_file(file),
        |v: &Vec<kiln_driver::KeptQualifiedRefCheck>| {
            !v.is_empty()
                && v.iter().all(|c| {
                    c.verdict.as_ref().is_err_and(|e| e.reason == RR && e.witness.is_none())
                })
        }
    );
    res!(out, "RequalSession::tag_refusal_at", s.tag_refusal_at(at), Err(RR));
    res!(out, "RequalSession::projected_owner", s.projected_owner(directive), Err(RR));
    res!(out, "RequalSession::projected_namespace", s.projected_namespace(tu), Err(RR));
    res!(out, "RequalSession::projected_ref_owner", s.projected_ref_owner(call), Err(RR));
    res!(out, "RequalSession::split_redeclarations", s.split_redeclarations(directive), Err(RR));
    res!(out, "RequalSession::split_ref_redeclarations", s.split_ref_redeclarations(call), Err(RR));

    // kiln_driver: the free queries.
    res!(out, "requal_admissible", requal_admissible(s, declarator, tu, true), Err(RR));
    res!(out, "respell_admissible", respell_admissible(s, dependent, 0, tu, false), Err(RR));
    res!(
        out,
        "respell_admissible_projected",
        respell_admissible_projected(s, qualified, 0, false),
        Err(RR)
    );
    res!(
        out,
        "respell_admissible_written",
        respell_admissible_written(s, dependent, 0, tu, &path_ab, false),
        Err(RR)
    );
    res!(out, "projected_respell_target", projected_respell_target(s, qualified, 0), Err(RR));
    res!(out, "placement_certificate", placement_certificate(s, qualified, 0, tu, false), Err(RR));
    res!(
        out,
        "respell_stringized_argument_admissible",
        respell_stringized_argument_admissible(s, qualified, 0, tu, false),
        Err(RR)
    );
    res!(
        out,
        "stringized_argument_certificate",
        stringized_argument_certificate(s, qualified, 0, tu, false),
        Err(RR)
    );
    let form = MemberDeclaratorForm::TrailingReturn;
    res!(
        out,
        "respell_member_declarator_admissible",
        respell_member_declarator_admissible(s, call, 0, tu, form),
        Err(RR)
    );
    res!(
        out,
        "respell_namespace_declarator_admissible",
        respell_namespace_declarator_admissible(s, declarator, 0, tu, form),
        Err(RR)
    );
    res!(
        out,
        "respell_out_of_line_in_place",
        respell_out_of_line_in_place(s, declarator, &[a], fresh),
        Err(RR)
    );
    res!(
        out,
        "respell_namespace_declarator_in_place",
        respell_namespace_declarator_in_place(s, declarator, &[a], fresh, form),
        Err(RR)
    );
    res!(
        out,
        "respell_member_declarator_in_place",
        respell_member_declarator_in_place(s, declarator, &[a], fresh, form),
        Err(RR)
    );
    let observer = TemplateIdObserver::CXX20;
    res!(
        out,
        "dependent_site_admissible",
        dependent_site_admissible(s, dependent, observer),
        Err(DependentSiteRefusal::LayoutNotRecorded)
    );
    res!(
        out,
        "dependent_site_respell_admissible",
        dependent_site_respell_admissible(
            s,
            dependent,
            DependentRespellSpelling::new(&[], false),
            observer
        ),
        Err(DependentRespellRefusal::LayoutNotRecorded)
    );
    res!(
        out,
        "forwarder_admissible",
        forwarder_admissible(s, &synthetic),
        Err(ForwarderReason::LayoutNotRecorded)
    );
    res!(
        out,
        "template_id_parse_admissible",
        template_id_parse_admissible(s, call, observer),
        Err(TemplateIdParseRefusal::LayoutNotRecorded)
    );
    res!(
        out,
        "namespace_introductions",
        namespace_introductions(ast, sm),
        Err(NamespaceIntroductionsError::LayoutNotRecorded)
    );
    let (offset, entity) = (u32::try_from(SRC.find("int u").unwrap()).unwrap(), a);
    res!(
        out,
        "using_decl_admissible",
        using_decl_admissible(fe, file, offset, &[], entity),
        Err(UsingDeclReason::LayoutNotRecorded)
    );
    res!(
        out,
        "FrontEnd::using_decl_admissible",
        fe.using_decl_admissible(file, offset, &[], entity),
        Err(UsingDeclReason::LayoutNotRecorded)
    );
    out
}

fn failing(verdicts: &[Verdict]) -> String {
    let mut s = String::new();
    for (name, ok, text) in verdicts {
        if !ok {
            let _ = writeln!(s, "  {name}: {text}");
        }
    }
    s
}

#[test]
fn every_view_entry_refuses_a_declined_unit() {
    let verdicts = parse("declined-table", SRC, false, |fe| {
        assert!(fe.ast.written_refs.ns_layout_declined());
        entries(fe)
    });
    assert_eq!(verdicts.len(), ENTRIES, "the table lost or gained an entry");
    let bad = failing(&verdicts);
    let n = verdicts.iter().filter(|v| !v.1).count();
    assert!(
        bad.is_empty(),
        "{n} of {ENTRIES} entries do not refuse with LayoutNotRecorded:\n{bad}"
    );
}

#[test]
fn no_entry_refuses_a_unit_with_its_layout() {
    let verdicts = parse("recorded-table", SRC, true, |fe| {
        assert!(!fe.ast.written_refs.ns_layout_declined());
        entries(fe)
    });
    assert_eq!(verdicts.len(), ENTRIES);
    let refused: Vec<_> =
        verdicts.iter().filter(|v| v.1 || v.2.contains("LayoutNotRecorded")).collect();
    assert!(refused.is_empty(), "{refused:#?}");
    let panicked: Vec<_> = verdicts.iter().filter(|v| v.2 == "panicked").collect();
    assert!(panicked.is_empty(), "{panicked:#?}");
}

#[test]
fn a_unit_with_its_layout_answers_as_before() {
    parse("recorded-answers", SRC, true, |fe| {
        let ast = fe.ast;
        let cf = NsCounterfactual::NONE;
        let tu = NsRef::Real(ast.tu);
        let names = ast.symbols();
        let path_ab = [names.get("a").unwrap(), names.get("b").unwrap()];
        let b = ns(ast, &["a", "b"]);
        assert_eq!(resolve_ns_path(ast, &cf, tu, &path_ab), Ok(Some(NsRef::Real(b))));
        let g = DeclName::ident(names.get("g").unwrap());
        assert!(lookup_in_namespace(ast, NsRef::Real(ns(ast, &["a"])), g, &cf).is_ok());
        assert!(NamespaceLookupAt::new(ast, fe.sm, &cf).is_ok());
        assert!(FriendView::new(ast, &cf).is_ok());
        let macro_name = names.get("TWICE").unwrap();
        let end = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(SRC.len() - 1).unwrap());
        assert!(matches!(ast.macro_state_at_checked(macro_name, end), Ok(Some(_))));
    });
}

/// Nothing of the layout is recorded: no macro history, no directive
/// sites, no position or elaborated-tag rows (the layout that holds them
/// is never begun), so the deprecated `macro_state_at` has nothing to
/// answer from, and `macro_state_at_checked` refuses.
#[test]
#[expect(deprecated, reason = "pins what the unchecked accessor reads on a declined unit")]
fn a_declined_unit_records_no_layout() {
    parse("declined-nothing", SRC, false, |fe| {
        let ast = fe.ast;
        assert!(ast.written_refs.ns_layout_declined());
        assert!(!ast.written_refs.records_ns_layout());
        let macro_name = ast.symbols().get("TWICE").unwrap();
        let file = fe.main_file.unwrap();
        for off in [0, SRC.find("namespace c").unwrap(), SRC.len() - 1] {
            let at = fe.sm.loc(file, u32::try_from(off).unwrap());
            assert_eq!(ast.macro_state_at(macro_name, at), None, "at {off}");
            assert_eq!(
                ast.macro_state_at_checked(macro_name, at),
                Err(NsViewError::LayoutNotRecorded),
                "at {off}"
            );
        }
    });
}

/// The text of every table the judging parse records, and of the
/// using-directive witnesses read from them.
fn tables(fe: &FrontEnd<'_, '_>) -> Vec<(&'static str, String)> {
    let ast = fe.ast;
    let w = &ast.written_refs;
    let mut rows = String::new();
    for (id, r) in w.iter() {
        let _ = writeln!(rows, "{id:?} {r:?}");
    }
    let mut keys = String::new();
    for (id, key) in w.subst_keys() {
        let _ = writeln!(keys, "{id:?} {key:?} {:?}", w.subst_rows(id));
    }
    for (id, r) in w.specs() {
        let _ = writeln!(keys, "spec {id:?} {r:?}");
    }
    // The formed-type record (spec/ast.md §18.12.10 (b), WP-5450) and the
    // formed keys the query answers from it, bytes per row.
    let k = written_ref_keys(ast, fe.sm, None);
    let mut formed = String::new();
    for (id, f) in w.formed_rows() {
        let _ = writeln!(formed, "{id:?} {f:?} {}", key_text(k.bytes(k.formed(id))));
    }
    for f in &k.formed {
        let _ = writeln!(formed, "key {:?} {}", f.row, key_text(k.bytes(f.key)));
    }
    let mut extents = format!("{:#?}\n", ast.decl_extents);
    extents.push_str(&ast.decl_extents.dump(ast, fe.sm, fe.main_file));
    let is_ns = |d: DeclId| ast.decls.get(d).kind() == DeclKind::Namespace;
    let moved: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| !is_ns(d) && ast.semantic_parent(d).is_some_and(|p| p != ast.tu && is_ns(p)))
        .collect();
    let mut index = UsingDirectiveWitnessIndex::new(ast, fe.sm, MovedDeclarations::Decls(&moved));
    let mut witness = String::new();
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() == DeclKind::UsingDirective {
            let _ = writeln!(witness, "{d:?} {:?}", index.query(d));
        }
    }
    vec![
        ("rows", rows),
        ("dump", w.dump(ast, fe.sm, fe.main_file)),
        ("keys", keys),
        ("formed", formed),
        ("extents", extents),
        ("pp", pp_text(fe.pp.record())),
        ("lookups", format!("{:#?}", fe.lookups)),
        ("decls", ast.decls.len().to_string()),
        ("witness", witness),
    ]
}

/// A key's bytes in hex, or the reason it has none.
fn key_text<E: std::fmt::Debug>(key: Result<&[u8], E>) -> String {
    match key {
        Ok(bytes) => bytes.iter().fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        }),
        Err(reason) => format!("{reason:?}"),
    }
}

/// The preprocessing record's text for a comparison: its `Debug` text with
/// the address-keyed definition index (`by_ptr`, keyed by `Arc` address,
/// so different in every parse) replaced by the sorted indices it maps to.
fn pp_text(record: Option<&kiln_pp::PpRecord>) -> String {
    let full = format!("{record:#?}");
    let mut out = String::new();
    let mut held: Vec<u32> = Vec::new();
    let mut inside = false;
    for line in full.lines() {
        if !inside && line.trim_start() == "by_ptr: {" {
            inside = true;
            continue;
        }
        if inside {
            if line.trim_start().starts_with('}') {
                held.sort_unstable();
                let _ = writeln!(out, "by_ptr (indices) {held:?}");
                inside = false;
            } else if let Ok(n) = line.trim().trim_end_matches(',').parse::<u32>() {
                held.push(n);
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

const SECOND: &str = "\
#include <stddef.h>
#define NS_BEGIN namespace lib { inline namespace v1 {
#define NS_END } }
NS_BEGIN
template<class T> struct Box { T value; static constexpr size_t size = sizeof(T); };
template<class T> constexpr T get(const Box<T>& b) { return b.value; }
struct Tag;
NS_END
namespace app {
using namespace lib;
namespace alias = lib::v1;
constexpr Box<int> box{3};
static_assert(get(box) == 3);
static_assert(alias::Box<long>::size == sizeof(long));
void take(struct lib::Tag*);
const char* where() { return __PRETTY_FUNCTION__; }
int line() { return __LINE__; }
}
";

/// Class template-ids of every kind the formed-type record keeps
/// (spec/ast.md §18.12.10 (b)): a default argument, an alias template, a
/// qualifier, a base-specifier, and a dependent one in a template body.
const FORMED: &str = "\
namespace n { template <class T, class D = int> struct V { static int k; }; template <class T> using W = V<T>; }
n::V<int> a;
n::W<long> b;
int c = n::V<char>::k;
struct B : n::V<short> {};
template <class T> struct G { n::V<T> d; };
";

/// The formed record of [`FORMED`] is not empty, so the twin compares
/// something: rows were recorded, keys answer, and the dependent row in
/// `G` answers a reason, not a key.
fn formed_is_recorded(fe: &FrontEnd<'_, '_>) {
    let w = &fe.ast.written_refs;
    let k = written_ref_keys(fe.ast, fe.sm, None);
    let rows: Vec<(WrittenRefId, FormedType)> = w.formed_rows().collect();
    assert!(rows.len() >= 5, "{rows:?}");
    for (phrase, name) in [
        ("n::V<int> a", "V"),
        ("n::W<long> b", "W"),
        ("n::V<char>::k", "V"),
        ("n::V<short> {}", "V"),
    ] {
        let id = row(fe, FORMED, phrase, name);
        assert!(matches!(w.formed(id), Some(FormedType::Class(_))), "{phrase}: {:?}", w.formed(id));
        assert!(k.bytes(k.formed(id)).is_ok(), "{phrase}: {:?}", k.formed(id));
    }
    let dependent = row(fe, FORMED, "n::V<T> d", "V");
    assert_eq!(w.formed(dependent), Some(FormedType::Dependent));
    assert_eq!(k.formed(dependent), Err(NoKeyReason::FormedDependent));
}

#[test]
fn every_table_is_the_same_with_the_layout_declined() {
    let mut seen: Vec<&'static str> = Vec::new();
    for (name, src) in [("twin-first", SRC), ("twin-second", SECOND), ("twin-formed", FORMED)] {
        let with = parse(name, src, true, |fe| {
            if src == FORMED {
                formed_is_recorded(fe);
            }
            tables(fe)
        });
        let without = parse(name, src, false, tables);
        assert_eq!(with.len(), without.len());
        for ((table, on), (_, off)) in with.iter().zip(&without) {
            assert_eq!(on, off, "{name}: the {table} table differs");
            if !on.is_empty() && !seen.contains(table) {
                seen.push(table);
            }
        }
    }
    // Every table had something to compare in one of the units.
    assert_eq!(seen.len(), 9, "{seen:?}");
}

// ---- The units without a layout today, with the option left on --------

/// What every no-layout path answers today, on the default option: the
/// verdicts of [`entries`] reduced to their text.
fn answers(fe: &FrontEnd<'_, '_>) -> Vec<(&'static str, String)> {
    entries(fe).into_iter().map(|(name, _, text)| (name, text)).collect()
}

/// Written references without extents: no layout is begun, and nothing
/// is declined. Each entry answers as it did before the option existed:
/// never `LayoutNotRecorded`.
#[test]
fn references_without_extents_keep_their_answers() {
    let dir = scratch("refs-no-extents");
    let path = dir.join("unit.cpp");
    std::fs::write(&path, SRC).unwrap();
    let mut o = options(true);
    o.decl_extents = false;
    let got = parse_with(&path, o, &[], |fe| {
        assert!(!fe.ast.written_refs.ns_layout_declined());
        let macro_name = fe.ast.symbols().get("TWICE").unwrap();
        let end = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(SRC.len() - 1).unwrap());
        assert_eq!(fe.ast.macro_state_at_checked(macro_name, end), Ok(None));
        (
            NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).err(),
            resolve_ns_path(
                fe.ast,
                &NsCounterfactual::NONE,
                NsRef::Real(fe.ast.tu),
                &[fe.ast.symbols().get("a").unwrap()],
            )
            .is_ok(),
            answers(fe),
        )
    });
    // The view builds without a layout; its answers then go without the
    // layout's evidence (spec/ast.md §4.3.1).
    assert_eq!(got.0, None);
    assert!(got.1);
    for (name, text) in &got.2 {
        assert!(!text.contains("LayoutNotRecorded"), "{name}: {text}");
    }
    // Pinned (WP-5457): with the layout missing, a session's tag query has
    // no evidence.
    let tag = got.2.iter().find(|(n, _)| *n == "RequalSession::tag_refusal_at").unwrap();
    assert_eq!(tag.1, "Err(NoEvidence)");
}

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn kiln(dir: &Path, args: &[&str]) {
    let o = Command::new(kilnpp())
        .arg("-std=c++20")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "kiln++ {args:?}:\n{stderr}");
}

const MODULE: &str = "export module m;\nexport namespace m { int h(); }\n";
const IMPORTER: &str = "import m;\nnamespace a { int g(); }\nint u = a::g() + m::h();\n";

/// A unit that imports a declaration image abandons its layout (images
/// carry declarations, not the source's directive sites): its views keep
/// today's answers on the default option, and a declined unit stays
/// declined. Both whether the image's producer recorded no written
/// references (no layout begun) or recorded them with extents (its layout
/// begun, on the default option); `pch_snapshot`'s
/// `the_layout_option_is_the_importers_own_across_an_image` also declines
/// it on the producer.
#[test]
fn an_image_import_abandons_the_layout_and_keeps_a_decline() {
    for producer in [&[][..], &["-fkiln-written-refs", "-fkiln-decl-extents"][..]] {
        image_import_answers(producer);
    }
}

fn image_import_answers(producer: &[&str]) {
    let dir = scratch(if producer.is_empty() { "image" } else { "image-refs" });
    std::fs::write(dir.join("m.cppm"), MODULE).unwrap();
    std::fs::write(dir.join("u.cpp"), IMPORTER).unwrap();
    let produce =
        [producer, &["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]].concat();
    kiln(&dir, &produce);
    let words = ["-fkiln-bmi-image", "-fmodule-file=m=m.pcm"];
    let path = dir.join("u.cpp");
    let mut opts = options(true);
    opts.working_directory = Some(dir.to_path_buf());
    let today = parse_with(&path, opts, &words, |fe| {
        assert!(!fe.ast.written_refs.ns_layout_declined());
        let pp = fe.pp.record().unwrap();
        let s = RequalSession::new(fe.ast, fe.sm, pp, &NsCounterfactual::NONE);
        let at = fe.sm.loc(fe.main_file.unwrap(), 0);
        (s.tag_refusal_at(at), NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).err())
    });
    // Pinned (WP-5457): the abandoned layout leaves the tag query without
    // evidence; the view itself still builds.
    assert_eq!(today.0, Err(RequalReason::NoEvidence));
    assert_eq!(today.1, None);
    let mut opts = options(false);
    opts.working_directory = Some(dir.to_path_buf());
    let declined = parse_with(&path, opts, &words, |fe| {
        assert!(fe.ast.written_refs.ns_layout_declined());
        let pp = fe.pp.record().unwrap();
        let s = RequalSession::new(fe.ast, fe.sm, pp, &NsCounterfactual::NONE);
        let at = fe.sm.loc(fe.main_file.unwrap(), 0);
        (s.tag_refusal_at(at), NamespaceLookupAt::new(fe.ast, fe.sm, &NsCounterfactual::NONE).err())
    });
    assert_eq!(declined.0, Err(RequalReason::LayoutNotRecorded));
    assert_eq!(declined.1, Some(NsViewError::LayoutNotRecorded));
}
