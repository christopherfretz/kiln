//! WP-6917: a selected namespace whose destination exists merges into it
//! ([namespace.def.general], [basic.link], [over.dcl]).

use std::collections::BTreeMap;

use super::{
    DeclId, DeclIdentityMove, DeclIdentityMoveError as Error, RENAME, parse, plain, scratch,
};
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_driver::front_end::FrontEnd;

fn namespace(fe: &FrontEnd<'_, '_>, path: &str) -> DeclId {
    let ast = fe.ast;
    let names = AstNames::for_keys(ast, fe.sm);
    ast.decls
        .ids()
        .find(|&d| ast.decls.get(d).kind() == DeclKind::Namespace && names.decl_key(d) == path)
        .unwrap_or_else(|| panic!("no namespace {path}"))
}

fn answer(fe: &FrontEnd<'_, '_>, moved: &[DeclId]) -> String {
    let names = AstNames::for_keys(fe.ast, fe.sm);
    let name = |d: DeclId| names.decl_key(d);
    match DeclIdentityMove::new(fe.ast, fe.sm, RENAME, moved, &[]) {
        Ok(_) => "accepted".to_owned(),
        Err(Error::DestinationCollision { incoming, existing }) => {
            format!("collision {} / {}", name(incoming), name(existing))
        }
        Err(Error::DestinationAmbiguous { incoming, scope }) => {
            format!("ambiguous {} in {}", name(incoming), name(scope))
        }
        Err(e) => format!("{e:?}"),
    }
}

/// The keys of the functions, variables and classes of a parse by name,
/// under `plan` or as they are.
fn keys(fe: &FrontEnd<'_, '_>, plan: Option<&DeclIdentityMove<'_>>) -> BTreeMap<String, Box<[u8]>> {
    let ast = fe.ast;
    let names = AstNames::for_keys(ast, fe.sm);
    let kinds = [DeclKind::Function, DeclKind::Var, DeclKind::CXXRecord, DeclKind::Namespace];
    ast.decls
        .ids()
        .filter(|&d| kinds.contains(&ast.decls.get(d).kind()) && ast.first(d) == d)
        .filter(|&d| !ast.decls.get(d).name().is_empty())
        .map(|d| {
            let key = plan.map_or_else(|| plain(fe, d), |p| p.declaration_key(d).unwrap());
            (names.decl_key(d), key)
        })
        .collect()
}

const PROGRAM: &str = "
namespace acme { inline int there() { return 3; } }
namespace legacy { inline int g() { return 4; } }
int main() { return acme::there() + legacy::g() - 7; }
";

#[test]
fn a_namespace_merges_into_a_populated_one_with_equal_keys() {
    let dir = scratch("move-merge-program");
    let path = dir.join("test.cpp");
    let (there, g) = ("inline int there() { return 3; }", "inline int g() { return 4; }");
    let main = "int main() { return acme::there() + acme::g() - 7; }";
    let afters = [
        format!("namespace acme {{ {there} {g} }} {main}"),
        format!("namespace acme {{ {g} {there} }} {main}"),
        format!("namespace acme {{ {there} }} namespace acme {{ {g} }} {main}"),
        format!("namespace acme {{ {g} }} namespace acme {{ {there} }} {main}"),
    ];
    let [acme, legacy, use_] = PROGRAM.trim().lines().collect::<Vec<_>>()[..] else { panic!() };
    let reversed = format!("{legacy}\n{acme}\n{use_}");
    for compat in [22, 19] {
        for before in [PROGRAM, &reversed] {
            let moved = parse(&path, before, compat, |fe| {
                let ns = namespace(fe, "legacy");
                let plan = DeclIdentityMove::new(fe.ast, fe.sm, RENAME, &[ns], &[]).unwrap();
                let there = keys(fe, None).remove("acme::there()").unwrap();
                let moved = keys(fe, Some(&plan));
                assert_eq!(moved["acme::there()"], there);
                assert_eq!(moved["legacy"], moved["acme"]);
                moved
            });
            for after in &afters {
                let after = parse(&path, after, compat, |fe| keys(fe, None));
                for (old, new) in [
                    ("acme::there()", "acme::there()"),
                    ("legacy::g()", "acme::g()"),
                    ("main()", "main()"),
                    ("legacy", "acme"),
                ] {
                    assert_eq!(moved[old], after[new], "{old}");
                }
                // The two namespaces are one, and there is nothing else new.
                assert_eq!(moved.len(), after.len() + 1);
            }
        }
        let clash = PROGRAM.replace("there", "g");
        parse(&path, &clash, compat, |fe| {
            assert_eq!(answer(fe, &[namespace(fe, "legacy")]), "collision legacy::g() / acme::g()");
        });
    }
}
