//! Client-added using-directives and split boundaries at a macro invocation's
//! file location order strictly before tokens expanded from that invocation
//! ([namespace.udir]/2, [cpp.replace], [cpp.rescan]).

use std::collections::HashSet;

use kiln_ast::decl::DeclKind;
use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{
    BoundarySide, NamespaceLookupAt, NsCounterfactual, NsRef, NsViewError, SplitSegment, SplitSide,
    SplitUsingDirective,
};
use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, RequalReason, RequalSession, respell_admissible,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

const MACRO_FORMS: [(&str, &str, &str); 3] = [
    ("object", "#define USE_INNER using namespace inner;\n", "USE_INNER"),
    (
        "nested",
        "#define INNER_DIR using namespace inner;\n#define USE_INNER INNER_DIR\n",
        "USE_INNER",
    ),
    ("function_like", "#define USE_INNER(ns) using namespace ns;\n", "USE_INNER(inner)"),
];

fn loc_of(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    let offset = u32::try_from(source.find(needle).unwrap()).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn rloc_of(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    let offset = u32::try_from(source.rfind(needle).unwrap()).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn expr_at(fe: &FrontEnd<'_, '_>, at: Loc) -> WrittenRefId {
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| (row.role == RefRole::Expr && row.range.lo == at).then_some(id))
        .unwrap_or_else(|| panic!("missing Expr row at {at:?}"))
}

fn find_using_directive_at_expansion(fe: &FrontEnd<'_, '_>, exp: Loc) -> DeclId {
    fe.ast
        .decl_extents
        .iter()
        .find_map(|(d, ext)| {
            (fe.ast.decls.get(d).kind() == DeclKind::UsingDirective
                && fe.sm.expansion_loc(ext.full.lo) == exp)
                .then_some(d)
        })
        .unwrap_or_else(|| panic!("missing UsingDirective expanded at {exp:?}"))
}

fn rooted_added(at: Loc, path: &[Symbol]) -> AddedUsingDirective<'_> {
    AddedUsingDirective {
        at,
        written: path,
        rooted: true,
        target: path,
        guard: false,
        at_boundary: None,
    }
}

fn rooted_split_dir(at: Loc, opening: DeclId, path: &[Symbol]) -> SplitUsingDirective<'_> {
    SplitUsingDirective {
        at,
        opening,
        written: path,
        rooted: true,
        target: path,
        guard: kiln_ast::ns_lookup::SplitNamespaceGuard::None,
        at_boundary: None,
    }
}

#[test]
fn added_directive_at_macro_invocation_induces_ambiguity_before_macro_using_directive() {
    let moved_opening = "namespace legacy { namespace inner { constexpr int moved = 22; } }";
    let tail = "int read_val() { return keep; }";

    for compat in ["19", "22"] {
        for (label, macro_def, invoke) in MACRO_FORMS {
            let source = format!(
                "namespace legacy {{ namespace inner {{ constexpr int keep = 11; }} }}\n\
                 {moved_opening}\n\
                 using namespace legacy;\n\
                 {macro_def}\
                 {invoke}\n\
                 {tail}\n"
            );
            let test = Sources::new("", &source);
            test.check(compat, |fe| {
                let ast = fe.ast;
                let pp = fe.pp.record().unwrap();
                let tu = NsRef::Real(ast.tu);
                let acme = ast.symbols().intern("acme");
                let acme_path = [acme];
                let moved_at = loc_of(fe, &source, moved_opening);
                let moved = ast.namespace_defs().find(|n| n.namespace_kw == moved_at).unwrap().decl;
                let moved_set = HashSet::from([moved]);
                let invoke_at = rloc_of(fe, &source, invoke);
                let after_at = loc_of(fe, &source, tail);
                let macro_ud = find_using_directive_at_expansion(fe, invoke_at);
                let keep_ref = expr_at(fe, rloc_of(fe, &source, "keep; }"));

                let at_session = RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    pp,
                    &[moved],
                    acme,
                    &[rooted_added(invoke_at, &acme_path)],
                )
                .unwrap();
                assert_eq!(
                    respell_admissible(&at_session, keep_ref, 0, tu, false),
                    Err(RequalReason::NoEvidence),
                    "c{compat} {label}: added directive at macro invocation must make inner ambiguous"
                );
                let at_lookup = NamespaceLookupAt::with_opening_split(
                    ast,
                    fe.sm,
                    &moved_set,
                    acme,
                    &[rooted_split_dir(invoke_at, ast.tu, &acme_path)],
                )
                .unwrap();
                assert_eq!(
                    at_lookup.split_directive_nominee(macro_ud),
                    Err(NsViewError::Unanswerable(macro_ud))
                );

                let after_session = RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    pp,
                    &[moved],
                    acme,
                    &[rooted_added(after_at, &acme_path)],
                )
                .unwrap();
                assert_eq!(
                    respell_admissible(&after_session, keep_ref, 0, tu, false),
                    Ok(vec![]),
                    "c{compat} {label}: added directive after macro invocation must not affect macro"
                );
                let after_lookup = NamespaceLookupAt::with_opening_split(
                    ast,
                    fe.sm,
                    &moved_set,
                    acme,
                    &[rooted_split_dir(after_at, ast.tu, &acme_path)],
                )
                .unwrap();
                assert!(matches!(after_lookup.split_directive_nominee(macro_ud), Ok(NsRef::Real(_))));
            });
            let base =
                source.replacen(moved_opening, &moved_opening.replacen("legacy", "acme", 1), 1);
            let edited_at = format!(
                "{}\nint main() {{ return read_val() != 11; }}\n",
                base.replacen(
                    &format!("\n{invoke}\n"),
                    &format!("\nusing namespace ::acme;\n{invoke}\n"),
                    1,
                )
            );
            clang(&test, compat, &edited_at, Some("ambiguous"));
            let edited_after = format!(
                "{}\nint main() {{ return read_val() != 11; }}\n",
                base.replacen(tail, &format!("using namespace ::acme;\n{tail}"), 1)
            );
            clang(&test, compat, &edited_after, None);
        }
    }
}

#[test]
fn added_directive_at_macro_invocation_enables_macro_using_directive() {
    let moved_opening = "namespace legacy { namespace inner { constexpr int moved = 22; } }";
    let tail = "int read_val() { return moved; }";

    for compat in ["19", "22"] {
        for (label, macro_def, invoke) in MACRO_FORMS {
            let source = format!(
                "namespace legacy {{ constexpr int keep = 11; }}\n\
                 {moved_opening}\n\
                 using namespace legacy;\n\
                 {macro_def}\
                 {invoke}\n\
                 {tail}\n"
            );
            let test = Sources::new("", &source);
            test.check(compat, |fe| {
                let ast = fe.ast;
                let pp = fe.pp.record().unwrap();
                let tu = NsRef::Real(ast.tu);
                let acme = ast.symbols().intern("acme");
                let inner = ast.symbols().intern("inner");
                let acme_path = [acme];
                let moved_at = loc_of(fe, &source, moved_opening);
                let moved = ast.namespace_defs().find(|n| n.namespace_kw == moved_at).unwrap().decl;
                let moved_set = HashSet::from([moved]);
                let invoke_at = rloc_of(fe, &source, invoke);
                let after_at = loc_of(fe, &source, tail);
                let macro_ud = find_using_directive_at_expansion(fe, invoke_at);
                let moved_ref = expr_at(fe, rloc_of(fe, &source, "moved; }"));

                let at_session = RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    pp,
                    &[moved],
                    acme,
                    &[rooted_added(invoke_at, &acme_path)],
                )
                .unwrap();
                assert_eq!(
                    respell_admissible(&at_session, moved_ref, 0, tu, false),
                    Ok(vec![]),
                    "c{compat} {label}: added directive at macro invocation must enable resolution"
                );
                let at_lookup = NamespaceLookupAt::with_opening_split(
                    ast,
                    fe.sm,
                    &moved_set,
                    acme,
                    &[rooted_split_dir(invoke_at, ast.tu, &acme_path)],
                )
                .unwrap();
                let nominee = at_lookup.split_directive_nominee(macro_ud).unwrap();
                assert!(matches!(nominee, NsRef::New(_)));
                assert_eq!(at_lookup.path(nominee).unwrap().as_deref(), Some(&[acme, inner][..]));

                let after_session = RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    pp,
                    &[moved],
                    acme,
                    &[rooted_added(after_at, &acme_path)],
                )
                .unwrap();
                assert_eq!(
                    respell_admissible(&after_session, moved_ref, 0, tu, false),
                    Err(RequalReason::NoEvidence),
                    "c{compat} {label}: added directive after macro invocation must not enable macro"
                );
                let after_lookup = NamespaceLookupAt::with_opening_split(
                    ast,
                    fe.sm,
                    &moved_set,
                    acme,
                    &[rooted_split_dir(after_at, ast.tu, &acme_path)],
                )
                .unwrap();
                assert_eq!(
                    after_lookup.split_directive_nominee(macro_ud),
                    Err(NsViewError::Unanswerable(macro_ud))
                );
            });
            let base =
                source.replacen(moved_opening, &moved_opening.replacen("legacy", "acme", 1), 1);
            let edited_at = format!(
                "{}\nint main() {{ return read_val() != 22; }}\n",
                base.replacen(
                    &format!("\n{invoke}\n"),
                    &format!("\nusing namespace ::acme;\n{invoke}\n"),
                    1,
                )
            );
            clang(&test, compat, &edited_at, None);
            let edited_after = format!(
                "{}\nint main() {{ return read_val() != 22; }}\n",
                base.replacen(tail, &format!("using namespace ::acme;\n{tail}"), 1)
            );
            clang(&test, compat, &edited_after, Some("no namespace named"));
        }
    }
}

#[test]
fn added_directive_at_macro_invocation_does_not_see_macro_using_directive() {
    let moved_opening = "namespace legacy { int moved = 1; }";
    let tail = "int anchor = 0;";
    let source = format!(
        "namespace legacy {{ namespace inner {{ int keep = 2; }} }}\n\
         {moved_opening}\n\
         #define USE_LEGACY using namespace legacy;\n\
         USE_LEGACY\n\
         {tail}\n"
    );
    let test = Sources::new("", &source);
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let legacy = ast.symbols().intern("legacy");
            let inner = ast.symbols().intern("inner");
            let written_path = [inner];
            let target_path = [legacy, inner];
            let moved_at = loc_of(fe, &source, moved_opening);
            let moved = ast.namespace_defs().find(|n| n.namespace_kw == moved_at).unwrap().decl;
            let invoke_at = rloc_of(fe, &source, "USE_LEGACY");
            let after_at = loc_of(fe, &source, tail);
            let dir = |at| AddedUsingDirective {
                at,
                written: &written_path,
                rooted: false,
                target: &target_path,
                guard: false,
                at_boundary: None,
            };
            assert_eq!(
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    pp,
                    &[moved],
                    acme,
                    &[dir(invoke_at)],
                )
                .unwrap()
                .added_directive_nomination(0),
                Err(RequalReason::DirectiveNomination),
                "c{compat}: added directive before USE_LEGACY must not see USE_LEGACY"
            );
            RequalSession::with_retained_openings(ast, fe.sm, pp, &[moved], acme, &[dir(after_at)])
                .unwrap()
                .added_directive_nomination(0)
                .unwrap();
        });
        let base = source.replacen(moved_opening, &moved_opening.replacen("legacy", "acme", 1), 1);
        clang(
            &test,
            compat,
            &format!(
                "{}\nint main() {{ return 0; }}\n",
                base.replacen("\nUSE_LEGACY\n", "\nusing namespace inner;\nUSE_LEGACY\n", 1)
            ),
            Some("no namespace named"),
        );
        clang(
            &test,
            compat,
            &format!(
                "{}\nint main() {{ return 0; }}\n",
                base.replacen(tail, &format!("using namespace inner;\n{tail}"), 1)
            ),
            None,
        );
    }
}

#[test]
fn added_directive_at_macro_invocation_does_not_see_macro_declaration() {
    let moved_opening = "namespace legacy { int moved = 1; }";
    let tail = "int anchor = 0;";
    let source = format!(
        "namespace legacy {{ int keep = 1; }}\n\
         {moved_opening}\n\
         #define OPEN_HELPER namespace helper {{ int h = 3; }}\n\
         OPEN_HELPER\n\
         {tail}\n"
    );
    let test = Sources::new("", &source);
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let acme = ast.symbols().intern("acme");
            let helper = ast.symbols().intern("helper");
            let helper_path = [helper];
            let moved_at = loc_of(fe, &source, moved_opening);
            let moved = ast.namespace_defs().find(|n| n.namespace_kw == moved_at).unwrap().decl;
            let invoke_at = rloc_of(fe, &source, "OPEN_HELPER");
            let after_at = loc_of(fe, &source, tail);
            assert_eq!(
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    pp,
                    &[moved],
                    acme,
                    &[rooted_added(invoke_at, &helper_path)],
                )
                .unwrap()
                .added_directive_nomination(0),
                Err(RequalReason::DirectiveNomination),
                "c{compat}: added directive before OPEN_HELPER must not see helper"
            );
            RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[moved],
                acme,
                &[rooted_added(after_at, &helper_path)],
            )
            .unwrap()
            .added_directive_nomination(0)
            .unwrap();
        });
        let base = source.replacen(moved_opening, &moved_opening.replacen("legacy", "acme", 1), 1);
        clang(
            &test,
            compat,
            &format!(
                "{}\nint main() {{ return 0; }}\n",
                base.replacen("\nOPEN_HELPER\n", "\nusing namespace ::helper;\nOPEN_HELPER\n", 1)
            ),
            Some("expected namespace name"),
        );
        clang(
            &test,
            compat,
            &format!(
                "{}\nint main() {{ return 0; }}\n",
                base.replacen(tail, &format!("using namespace ::helper;\n{tail}"), 1)
            ),
            None,
        );
    }
}

#[test]
fn added_directive_at_multi_item_macro_precedes_all_expanded_items() {
    let moved_opening = "namespace legacy { namespace inner { constexpr int moved = 29; } }";
    let tail = "int after_read() { return moved; }";
    let source = format!(
        "namespace legacy {{ constexpr int keep = 11; }}\n\
         {moved_opening}\n\
         using namespace legacy;\n\
         #define USE_AND_REF using namespace inner; int ref_val = moved;\n\
         USE_AND_REF\n\
         {tail}\n"
    );
    let test = Sources::new("", &source);
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let inner = ast.symbols().intern("inner");
            let acme_path = [acme];
            let moved_at = loc_of(fe, &source, moved_opening);
            let moved = ast.namespace_defs().find(|n| n.namespace_kw == moved_at).unwrap().decl;
            let moved_set = HashSet::from([moved]);
            let invoke_at = rloc_of(fe, &source, "USE_AND_REF");
            let after_at = loc_of(fe, &source, tail);
            let macro_ud = find_using_directive_at_expansion(fe, invoke_at);
            let moved_ref = expr_at(fe, rloc_of(fe, &source, "moved; }"));

            let at_session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[moved],
                acme,
                &[rooted_added(invoke_at, &acme_path)],
            )
            .unwrap();
            assert_eq!(respell_admissible(&at_session, moved_ref, 0, tu, false), Ok(vec![]));

            let at_lookup = NamespaceLookupAt::with_opening_split(
                ast,
                fe.sm,
                &moved_set,
                acme,
                &[rooted_split_dir(invoke_at, ast.tu, &acme_path)],
            )
            .unwrap();
            let nominee = at_lookup.split_directive_nominee(macro_ud).unwrap();
            assert_eq!(at_lookup.path(nominee).unwrap().as_deref(), Some(&[acme, inner][..]));
            assert_eq!(
                at_lookup.lookup_namespace_at(invoke_at, ast.tu, &[inner], false).unwrap(),
                Some(nominee)
            );

            let after_lookup = NamespaceLookupAt::with_opening_split(
                ast,
                fe.sm,
                &moved_set,
                acme,
                &[rooted_split_dir(after_at, ast.tu, &acme_path)],
            )
            .unwrap();
            assert_eq!(
                after_lookup.split_directive_nominee(macro_ud),
                Err(NsViewError::Unanswerable(macro_ud))
            );
            assert_eq!(
                after_lookup.lookup_namespace_at(invoke_at, ast.tu, &[inner], false).unwrap(),
                None
            );
        });
        let base = source.replacen(moved_opening, &moved_opening.replacen("legacy", "acme", 1), 1);
        clang(
            &test,
            compat,
            &format!(
                "{}\nint main() {{ return !(ref_val == 29 && after_read() == 29); }}\n",
                base.replacen("\nUSE_AND_REF\n", "\nusing namespace ::acme;\nUSE_AND_REF\n", 1)
            ),
            None,
        );
        clang(
            &test,
            compat,
            &format!(
                "{}\nint main() {{ return 0; }}\n",
                base.replacen(tail, &format!("using namespace ::acme;\n{tail}"), 1)
            ),
            Some("no namespace named"),
        );
    }
}

#[test]
fn added_directive_at_alias_macro_precedes_expanded_alias() {
    let moved_opening = "namespace legacy { namespace inner { constexpr int moved = 29; } }";
    let alias_tail = "int read_alias() { return alias::keep; }";
    let source = format!(
        "namespace legacy {{ namespace inner {{ constexpr int keep = 41; }} }}\n\
         {moved_opening}\n\
         using namespace legacy;\n\
         #define ALIAS_INNER namespace alias = inner;\n\
         ALIAS_INNER\n\
         {alias_tail}\n"
    );
    let test = Sources::new("", &source);
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let acme_path = [acme];
            let moved_at = loc_of(fe, &source, moved_opening);
            let moved = ast.namespace_defs().find(|n| n.namespace_kw == moved_at).unwrap().decl;
            let invoke_at = rloc_of(fe, &source, "ALIAS_INNER");
            let after_at = loc_of(fe, &source, alias_tail);
            let keep_ref = expr_at(fe, rloc_of(fe, &source, "keep; }"));

            let at_session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[moved],
                acme,
                &[rooted_added(invoke_at, &acme_path)],
            )
            .unwrap();
            assert_eq!(
                respell_admissible(&at_session, keep_ref, 0, tu, false),
                Err(RequalReason::NoEvidence),
                "c{compat}: added directive at ALIAS_INNER must make inner ambiguous"
            );

            let after_session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[moved],
                acme,
                &[rooted_added(after_at, &acme_path)],
            )
            .unwrap();
            assert_eq!(
                respell_admissible(&after_session, keep_ref, 0, tu, false),
                Ok(vec![]),
                "c{compat}: added directive after ALIAS_INNER must not affect alias"
            );
        });
        let base = source.replacen(moved_opening, &moved_opening.replacen("legacy", "acme", 1), 1);
        clang(
            &test,
            compat,
            &format!(
                "{}\nint main() {{ return read_alias() != 41; }}\n",
                base.replacen("\nALIAS_INNER\n", "\nusing namespace ::acme;\nALIAS_INNER\n", 1)
            ),
            Some("ambiguous"),
        );
        clang(
            &test,
            compat,
            &format!(
                "{}\nint main() {{ return read_alias() != 41; }}\n",
                base.replacen(alias_tail, &format!("using namespace ::acme;\n{alias_tail}"), 1)
            ),
            None,
        );
    }
}

#[test]
fn non_macro_directive_ordering_baseline() {
    let moved_opening = "namespace legacy { namespace inner { constexpr int moved = 22; } }";
    let ud_line = "using namespace inner;";
    let tail = "int read_keep() { return keep; }";
    let source = format!(
        "namespace legacy {{ namespace inner {{ constexpr int keep = 19; }} }}\n\
         {moved_opening}\n\
         using namespace legacy;\n\
         \n\
         {ud_line}\n\
         {tail}\n"
    );
    let test = Sources::new("", &source);
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let acme_path = [acme];
            let moved_at = loc_of(fe, &source, moved_opening);
            let moved = ast.namespace_defs().find(|n| n.namespace_kw == moved_at).unwrap().decl;
            let ud_at = loc_of(fe, &source, ud_line);
            let before_at = Loc::from_raw(ud_at.to_raw() - 1);
            let after_at = loc_of(fe, &source, tail);
            let keep_ref = expr_at(fe, rloc_of(fe, &source, "keep; }"));
            let directive = find_using_directive_at_expansion(fe, ud_at);
            let row = ast
                .written_refs
                .iter()
                .find_map(|(id, row)| {
                    (row.role == RefRole::UsingDirective && row.enclosing == Some(directive))
                        .then_some(id)
                })
                .unwrap();

            for (tag, pos) in [("before", before_at), ("at", ud_at)] {
                let s = RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    pp,
                    &[moved],
                    acme,
                    &[rooted_added(pos, &acme_path)],
                )
                .unwrap();
                assert_eq!(
                    s.respelled_directives(),
                    [row],
                    "c{compat} {tag}: non-macro directive must see added directive at/before it"
                );
                assert_eq!(
                    respell_admissible(&s, row, 0, tu, false),
                    Err(RequalReason::QualifierUnstable)
                );
                assert_eq!(respell_admissible(&s, keep_ref, 0, tu, false), Ok(vec![]));
            }
            let s_after = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &[moved],
                acme,
                &[rooted_added(after_at, &acme_path)],
            )
            .unwrap();
            assert!(s_after.respelled_directives().is_empty());
            assert_eq!(
                respell_admissible(&s_after, keep_ref, 0, tu, false),
                Ok(vec![]),
                "c{compat}: non-macro directive must not see added directive after it"
            );
        });
        let base = source.replacen(moved_opening, &moved_opening.replacen("legacy", "acme", 1), 1);
        let before = format!("using namespace ::acme;\n{ud_line}");
        let respelled = "using namespace ::acme;\nusing namespace ::legacy::inner;";
        let after = format!("using namespace ::acme;\n{tail}");
        for (program, diagnostic) in [
            (base.replacen(ud_line, &before, 1), Some("ambiguous")),
            (base.replacen(ud_line, respelled, 1), None),
            (base.replacen(tail, &after, 1), None),
        ] {
            let program = format!("{program}\nint main() {{ return read_keep() != 19; }}\n");
            clang(&test, compat, &program, diagnostic);
        }
    }
}

#[test]
fn non_macro_directive_ending_at_macro_start_precedes_macro() {
    let moved_only = "namespace legacy { constexpr int moved = 7; }";
    let tail = "int read_keep() { return keep; }";
    let source = format!(
        "namespace legacy {{ namespace inner {{ constexpr int keep = 19; }} }}\n\
         {moved_only}\n\
         #define USE_INNER using namespace inner;\n\
         using namespace legacy;USE_INNER\n\
         {tail}\n"
    );
    let test = Sources::new("", &source);
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let moved_at = loc_of(fe, &source, moved_only);
            let moved = ast.namespace_defs().find(|n| n.namespace_kw == moved_at).unwrap().decl;
            let keep_ref = expr_at(fe, rloc_of(fe, &source, "keep; }"));
            let session =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[moved], acme, &[]).unwrap();
            assert_eq!(
                respell_admissible(&session, keep_ref, 0, tu, false),
                Ok(vec![]),
                "c{compat}: non-macro using-directive ending at macro start must precede macro"
            );
        });
        let edited = format!(
            "{}\nint main() {{ return read_keep() != 19; }}\n",
            source.replacen(moved_only, &moved_only.replacen("legacy", "acme", 1), 1)
        );
        clang(&test, compat, &edited, None);
    }
}

#[test]
fn split_segment_reopen_at_macro_invocation_precedes_macro_tokens() {
    let source = "\
namespace legacy {
constexpr int keep = 1;
#define USE_LEG using namespace legacy;
USE_LEG
constexpr int moved = 31;
}
";
    let test = Sources::new("", source);
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let op = opening(fe, "main.cpp", "legacy");
            let cut = rloc_of(fe, source, "USE_LEG");
            let macro_ud = find_using_directive_at_expansion(fe, cut);
            let lookup = NamespaceLookupAt::with_split_segments(
                ast,
                fe.sm,
                &[
                    SplitSegment {
                        opening: op,
                        start: None,
                        end: Some(cut),
                        side: SplitSide::Retained,
                    },
                    SplitSegment {
                        opening: op,
                        start: Some(cut),
                        end: None,
                        side: SplitSide::Moved,
                    },
                ],
                acme,
                &[],
            )
            .unwrap();
            let found = lookup.split_directive_respelling(macro_ud, &[acme], false).unwrap();
            assert_eq!(
                found.and_then(|ns| lookup.path(ns).ok().flatten()).as_deref(),
                Some(&[acme][..]),
                "c{compat}: reopen at macro invocation boundary must be visible inside macro"
            );
        });
        let edited = "\
namespace legacy {
constexpr int keep = 1;
}
namespace acme {
#define USE_ACME using namespace acme;
USE_ACME
constexpr int moved = 31;
}
int main() { return acme::moved != 31; }
";
        clang(&test, compat, edited, None);
    }
}

#[test]
fn split_segment_boundary_directive_at_macro_invocation() {
    let box_opening =
        "namespace legacy { namespace box { namespace inner { constexpr int val = 47; } } }";
    let source = format!(
        "{box_opening}\n\
         namespace legacy {{\n\
         using namespace box;\n\
         constexpr int keep = 1;\n\
         #define USE_INNER using namespace inner;\n\
         USE_INNER\n\
         int read_val() {{ return val; }}\n\
         }}\n"
    );
    let test = Sources::new("", &source);
    let seg = |opening, start, end, side| OpeningWrapSegment { opening, start, end, side };
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let (ast, pp) = (fe.ast, fe.pp.record().unwrap());
            let tu = NsRef::Real(ast.tu);
            let acme = ast.symbols().intern("acme");
            let legacy = ast.symbols().intern("legacy");
            let acme_box = [acme, ast.symbols().intern("box")];
            let roots: Vec<_> = ast
                .namespace_defs()
                .filter(|n| ast.decls.get(n.decl).name().as_ident() == Some(legacy))
                .map(|n| n.decl)
                .collect();
            let (op0, op1) = (roots[0], roots[1]);
            let cut = rloc_of(fe, &source, "USE_INNER");
            let val_ref = expr_at(fe, rloc_of(fe, &source, "val; }"));
            let segments = [
                seg(op0, None, None, SplitSide::Moved),
                seg(op1, None, Some(cut), SplitSide::Retained),
                seg(op1, Some(cut), None, SplitSide::Moved),
            ];
            let check_side = |side| {
                let dir = AddedUsingDirective {
                    at: cut,
                    written: &acme_box,
                    rooted: true,
                    target: &acme_box,
                    guard: false,
                    at_boundary: Some(side),
                };
                let s = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    pp,
                    &[op0, op1],
                    &segments,
                    acme,
                    &[dir],
                )
                .unwrap();
                respell_admissible(&s, val_ref, 0, tu, false)
            };
            assert_eq!(check_side(BoundarySide::StartsSegment), Ok(vec![]));
            assert_eq!(check_side(BoundarySide::EndsSegment), Err(RequalReason::NoEvidence));
        });
        let base = source
            .replacen(box_opening, &box_opening.replacen("legacy", "acme", 1), 1)
            .replacen("using namespace box;", "using namespace ::acme::box;", 1);
        for (replacement, err) in [
            ("\n}\nnamespace acme {\nusing namespace ::acme::box;\nUSE_INNER\n", None),
            (
                "\nusing namespace ::acme::box;\n}\nnamespace acme {\nUSE_INNER\n",
                Some("no namespace named"),
            ),
        ] {
            let program = format!(
                "{}\nint main() {{ return acme::read_val() != 47; }}\n",
                base.replacen("\nUSE_INNER\n", replacement, 1)
            );
            clang(&test, compat, &program, err);
        }
    }
}

#[test]
fn with_placements_moved_directive_at_macro_invocation() {
    let source = "\
namespace donor { constexpr int val = 53; }
namespace carrier { using namespace ::donor; }
namespace other { constexpr int val = 99; }
using namespace other;
#define REF_MACRO int ref_val = val;
REF_MACRO
int tail = 0;
";
    let test = Sources::new("", source);
    for compat in ["19", "22"] {
        test.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let carrier_ns = opening(fe, "main.cpp", "carrier");
            let other_ns = opening(fe, "main.cpp", "other");
            let ud = ast
                .members(carrier_ns)
                .find(|&d| ast.decls.get(d).kind() == DeclKind::UsingDirective)
                .unwrap();
            let val_name = DeclName::ident(ast.symbols().intern("val"));
            let other_val = ast.lookup_local(other_ns, val_name).iter().next().unwrap();
            let invoke_at = rloc_of(fe, source, "REF_MACRO");
            let after_at = loc_of(fe, source, "int tail = 0;");

            let add = [(tu, ud)];
            let remove = [(NsRef::Real(carrier_ns), ud)];
            let cf = NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };

            let at_lookup =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(ud, invoke_at)]).unwrap();
            let ambig = at_lookup
                .lookup(invoke_at, ast.tu, &[], false, val_name, LookupKind::Ordinary)
                .unwrap()
                .unwrap();
            assert!(
                ambig.found.is_ambiguous(),
                "c{compat}: moved directive placed at REF_MACRO must be visible at REF_MACRO"
            );

            let after_lookup =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &[(ud, after_at)]).unwrap();
            let found = after_lookup
                .lookup(invoke_at, ast.tu, &[], false, val_name, LookupKind::Ordinary)
                .unwrap()
                .unwrap();
            let NsLookupResult::Found(entries) = found.found else {
                panic!("c{compat}: expected unambiguous other::val, got {:?}", found.found);
            };
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].decl, other_val);
        });
        let edited_at = "\
namespace donor { constexpr int val = 53; }
namespace carrier { }
namespace other { constexpr int val = 99; }
using namespace other;
#define REF_MACRO int ref_val = val;
using namespace ::donor;
REF_MACRO
int tail = 0;
int main() { return ref_val != 99; }
";
        clang(&test, compat, edited_at, Some("ambiguous"));
        let edited_after = "\
namespace donor { constexpr int val = 53; }
namespace carrier { }
namespace other { constexpr int val = 99; }
using namespace other;
#define REF_MACRO int ref_val = val;
REF_MACRO
using namespace ::donor;
int tail = 0;
int main() { return ref_val != 99; }
";
        clang(&test, compat, edited_after, None);
    }
}
