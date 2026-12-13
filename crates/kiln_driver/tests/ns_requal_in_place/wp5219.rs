//! Split namespace proofs for omitted inline parents and site-bounded views.
//! The directive-pair case is reduced from downstream code.

use super::*;
use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{SplitSegment, SplitSide};

fn moved(opening: DeclId) -> SplitSegment {
    SplitSegment { opening, start: None, end: None, side: SplitSide::Moved }
}

fn roots(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    let legacy = fe.ast.symbols().intern("legacy");
    fe.ast
        .namespace_defs()
        .filter(|d| {
            d.parent == fe.ast.tu && fe.ast.decls.get(d.decl).name().as_ident() == Some(legacy)
        })
        .map(|d| d.decl)
        .collect()
}

fn directives(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    fe.ast
        .decls
        .ids()
        .filter(|&d| {
            fe.ast.decls.get(d).kind() == DeclKind::UsingDirective
                && fe.ast.decl_extent(d).is_some()
        })
        .collect()
}

fn projected_legacy_at(
    fe: &FrontEnd<'_, '_>,
    segments: &[SplitSegment],
    directive: DeclId,
) -> Result<Option<NsRef>, NsViewError> {
    NamespaceLookupAt::lookup_split_namespace_at(
        fe.ast,
        fe.sm,
        segments,
        fe.ast.symbols().intern("acme"),
        &[],
        (fe.ast.decl_extent(directive).unwrap().name.lo, directive),
        (&[fe.ast.symbols().intern("legacy")], false),
    )
}

#[test]
fn omitted_inline_parent_has_the_explicit_forms_split_nomination() {
    for compat in ["19", "22"] {
        for outer in [false, true] {
            let inline = if outer { "inline namespace v0 { " } else { "" };
            let close = if outer { " }" } else { "" };
            let prior = |body| {
                format!(
                    "namespace legacy {{ {inline}inline namespace v1 {{ namespace sys {{ {body} }} }}{close} }}"
                )
            };
            let header = format!("{}\n{}", prior("int stays;"), prior("int moving();"));
            let late = "int moving() { return 2; }";
            for reopening in
                [prior(late), format!("namespace legacy {{ namespace sys {{ {late} }} }}")]
            {
                let source = format!(
                    "#include \"lookup.h\"\nusing namespace legacy;\nusing namespace sys;\n{reopening}"
                );
                Sources::new(&header, &source).check(compat, |fe| {
                    let [retained, own, reopen] = roots(fe).try_into().unwrap();
                    let [old, follower] = directives(fe).try_into().unwrap();
                    let names = fe.ast.symbols();
                    let (legacy, sys, acme) =
                        (names.intern("legacy"), names.intern("sys"), names.intern("acme"));
                    let segments = [moved(own), moved(reopen)];
                    let split =
                        NamespaceLookupAt::with_split_segments(fe.ast, fe.sm, &segments, acme, &[])
                            .unwrap();
                    assert_eq!(
                        split.split_directive_respelling(old, &[legacy], false),
                        Ok(Some(NsRef::Real(fe.ast.first(retained))))
                    );
                    assert!(matches!(
                        split.split_directive_respelling(old, &[acme], true),
                        Ok(Some(NsRef::New(_)))
                    ));
                    assert_eq!(
                        split.split_directive_respelling(follower, &[sys], false),
                        Ok(Some(NsRef::Real(fe.ast.first(fe.ast.using_target(follower).unwrap()))))
                    );
                });
            }
        }
    }
}

#[test]
fn later_inline_child_does_not_make_an_earlier_reopening_ambiguous() {
    let source = "namespace legacy { inline namespace v1 { namespace sys {} } }
namespace legacy { namespace sys {} }
namespace legacy { inline namespace v2 { namespace sys {} } }
";
    let files = Sources::new("", source);
    for compat in ["19", "22"] {
        files.check(compat, |fe| {
            let segments: Vec<_> = roots(fe).into_iter().map(moved).collect();
            let acme = fe.ast.symbols().intern("acme");
            assert!(
                NamespaceLookupAt::with_split_segments(fe.ast, fe.sm, &segments, acme, &[]).is_ok()
            );
        });
    }
}

#[test]
fn two_visible_inline_parents_cannot_certify_one_reopening() {
    let source = "namespace legacy {
  inline namespace v1 { namespace sys {} }
  inline namespace v2 { namespace sys {} }
}
namespace legacy { namespace sys {} }
";
    let files = Sources::new("", source);
    for compat in ["19", "22"] {
        files.check(compat, |fe| {
            let segments: Vec<_> = roots(fe).into_iter().map(moved).collect();
            let acme = fe.ast.symbols().intern("acme");
            let result =
                NamespaceLookupAt::with_split_segments(fe.ast, fe.sm, &segments, acme, &[]);
            assert!(matches!(result, Err(NsViewError::Unanswerable(_))));
        });
    }
}

const INLINE_PARENT: &str = "namespace legacy { inline namespace v1 { namespace sys {} } }\n";
const OMITTED: &str = "namespace legacy { namespace sys {} }\n";

#[test]
fn a_refusing_moved_opening_limits_only_sites_it_can_reach() {
    let source = format!(
        "{INLINE_PARENT}namespace legacy {{ int moved; }}\n\
         namespace decoy {{ struct legacy {{}}; }} using namespace decoy;\n\
         using namespace legacy;\n{OMITTED}using namespace legacy;\n"
    );
    let files = Sources::new("", &source);
    for compat in ["19", "22"] {
        files.check(compat, |fe| {
            let [retained, earlier, later] = roots(fe).try_into().unwrap();
            let [_, before, after] = directives(fe).try_into().unwrap();
            let segments = [moved(earlier), moved(later)];
            let acme = fe.ast.symbols().intern("acme");
            let whole = NamespaceLookupAt::with_split_segments(fe.ast, fe.sm, &segments, acme, &[]);
            assert!(matches!(whole, Err(NsViewError::Unanswerable(_))));
            assert_eq!(projected_legacy_at(fe, &segments, before), Ok(Some(NsRef::Real(retained))));
            assert!(matches!(
                projected_legacy_at(fe, &segments, after),
                Err(NsViewError::Unanswerable(_))
            ));
        });
    }
}

#[test]
fn refusing_headers_follow_include_order_and_macro_openings_keep_the_refusal() {
    for compat in ["19", "22"] {
        for (header, first, answers) in [
            (OMITTED, false, true),
            (OMITTED, true, false),
            ("#define OPEN namespace legacy { namespace sys {} }\nOPEN\n", false, false),
        ] {
            let include = "#include \"lookup.h\"\n";
            let nomination = "using namespace legacy;\n";
            let source = if first {
                format!("{INLINE_PARENT}{include}{nomination}")
            } else {
                format!("{INLINE_PARENT}{nomination}{include}")
            };
            Sources::new(header, &source).check(compat, |fe| {
                let [retained, refusing] = roots(fe).try_into().unwrap();
                let [directive] = directives(fe).try_into().unwrap();
                let result = projected_legacy_at(fe, &[moved(refusing)], directive);
                if answers {
                    assert_eq!(result, Ok(Some(NsRef::Real(retained))));
                } else {
                    assert!(matches!(result, Err(NsViewError::Unanswerable(_))), "{result:?}");
                }
            });
        }
    }
}

#[test]
fn prior_import_keeps_a_later_opening_refusal() {
    use std::process::Command;

    for compat in ["19", "22"] {
        let source = format!("import prefix;\n{INLINE_PARENT}using namespace legacy;\n{OMITTED}");
        let sources = Sources::new("", &source);
        std::fs::write(sources.0.join("prefix.cppm"), "export module prefix;\n").unwrap();
        let compiler = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        let output = Command::new(compiler)
            .current_dir(&sources.0)
            .args(["-std=c++20", &format!("-fclang-compat={compat}")])
            .args(["--precompile", "prefix.cppm", "-o", "prefix.pcm"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let module = format!("-fmodule-file=prefix={}", sources.0.join("prefix.pcm").display());
        sources.check_with_args(compat, &["-std=c++20", &module], |fe| {
            let [_, refusing] = roots(fe).try_into().unwrap();
            let [directive] = directives(fe).try_into().unwrap();
            let result = projected_legacy_at(fe, &[moved(refusing)], directive);
            assert!(matches!(result, Err(NsViewError::Unanswerable(_))), "{result:?}");
        });
    }
}
