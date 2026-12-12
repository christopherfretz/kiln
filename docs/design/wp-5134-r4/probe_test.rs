//! Local probe (not committed): prints entity keys for a command line.
#![forbid(unsafe_code)]

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::friend_form::FriendEntity;
use kiln_ast::types::TypeNames;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

#[test]
fn probe() {
    let Ok(raw) = std::env::var("PROBE_ARGS") else { return };
    let want = std::env::var("PROBE_NAMES").unwrap_or_default();
    let want: Vec<&str> = want.split(',').filter(|s| !s.is_empty()).collect();
    let cl: Vec<String> = raw.split('\n').filter(|s| !s.is_empty()).map(str::to_owned).collect();
    let r = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
        let (ast, sm) = (fe.ast, fe.sm);
        let pos = |d: DeclId| {
            sm.line_col(sm.spelling_loc(ast.decls.get(d).loc())).map_or("?".to_owned(), |lc| {
                let f = sm.file_name(lc.file);
                let f = f.rsplit('/').next().unwrap_or("").to_owned();
                format!("{f}:{}:{}", lc.line, lc.col)
            })
        };
        let written = |d: DeclId| {
            ast.instantiated_from(d).is_none()
                && ast.decls.lexical_ctx(d).is_none_or(|l| {
                    ast.decls.get(l).kind() != DeclKind::ClassTemplateSpecialization
                        && ast.instantiated_from(l).is_none()
                })
        };
        let mut out = Vec::new();
        for d in ast.decls.ids().filter(|&d| written(d)) {
            let n = ast.decls.get(d);
            let mut name = String::new();
            match n.kind() {
                DeclKind::Friend => {
                    let (what, e) = match ast.friend_entity(d) {
                        FriendEntity::Redeclares(e) => ("redeclares", Some(e)),
                        FriendEntity::NewFriendOnly(e) => ("new-friend-only", Some(e)),
                        FriendEntity::NamedPerSpecialization(e) => ("per-specialization", e),
                        FriendEntity::Type => ("type", None),
                    };
                    let at = e.map(|e| pos(e)).unwrap_or_default();
                    let nm = e.map(|e| {
                        let mut s = String::new();
                        AstNames::new(ast).write_decl_name(e, true, &mut s);
                        s
                    });
                    let nm = nm.unwrap_or_default();
                    if want.is_empty() || want.iter().any(|w| nm.rsplit("::").next() == Some(w)) {
                        out.push(format!("friend {}: {what} {nm} {at}", pos(d)));
                    }
                }
                DeclKind::ClassTemplate
                | DeclKind::FunctionTemplate
                | DeclKind::Function
                | DeclKind::CXXRecord
                    if ast.described_template(d).is_none()
                        && !n.has(kiln_ast::decl::DeclFlags::IMPLICIT)
                        && !n.has(kiln_ast::decl::DeclFlags::INJECTED) =>
                {
                    AstNames::new(ast).write_decl_name(d, true, &mut name);
                    if want.is_empty() || want.iter().any(|w| name.rsplit("::").next() == Some(w)) {
                        let first = pos(ast.first(d));
                        let link = if ast.is_pattern_friend_link(d) { " [off-chain]" } else { "" };
                        out.push(format!("{name} {}: first {first}{link}", pos(d)));
                    }
                }
                _ => {}
            }
        }
        out.sort();
        out
    })
    .unwrap();
    println!("PROBE errors={} first={:?}", r.errors, r.first_error.as_ref().map(|e| format!("{e:?}")));
    for l in r.value.unwrap_or_default() {
        println!("PROBE {l}");
    }
}
