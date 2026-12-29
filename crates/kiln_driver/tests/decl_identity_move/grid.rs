//! A move into a namespace with a declaration of the same name. Each cell
//! parses the source and the text of the edit separately.
use super::{
    DeclIdentityMove, DeclIdentityMoveError as Error, FrontEnd, FrontEndOptions, RENAME,
    decl_identity_key, run_front_end, scratch,
};
use kiln_ast::decl::DeclKind as K;
use kiln_ast::dump::AstNames;
use kiln_driver::DestinationCollisionKind as Collision;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

const PRELUDE: &str = "namespace o {void n(int);} namespace c {void n(char);} namespace v0 {int n;} namespace t {struct n {};} namespace e {enum class E {n};} ";
const FORMS: &[(&str, &str)] = &[
    ("int-fn", "void n(int);"),
    ("char-fn", "void n(char);"),
    ("template-fn", "template<class T> void n(T);"),
    ("var", "int n;"),
    ("var-template", "template<class T> int n;"),
    ("class", "struct n {};"),
    ("class-template", "template<class T> struct n {};"),
    ("typedef", "typedef int n;"),
    ("alias", "using n = char;"),
    ("alias-template", "template<class T> using n=T;"),
    ("concept", "template<class T> concept n = true;"),
    ("ns-alias", "namespace n = o;"),
    ("enum", "enum E0 {n};"),
    ("anonymous", "enum {before_n,n};"),
    ("scoped", "enum class n {x};"),
    ("using-int", "using o::n;"),
    ("using-char", "using c::n;"),
    ("using-var", "using v0::n;"),
    ("using-tag", "using t::n;"),
    ("using-enum", "using enum e::E;"),
    ("using-more", "using o::n;"),
];

fn program(reach: &str, source: &str, a: usize, b: usize) -> String {
    let there = FORMS[b].1;
    let landing = match reach {
        "inline" => format!("inline namespace inner {{ {there} }}"),
        "unnamed" => format!("namespace {{ {there} }}"),
        "directive" => format!("namespace inner {{ {there} }} using namespace inner;"),
        "direct" => there.to_owned(),
        _ => unreachable!(),
    };
    let extra = if FORMS[a].0 == "using-more" || FORMS[b].0 == "using-more" {
        "namespace o {void n(long);}"
    } else {
        ""
    };
    format!(
        "{PRELUDE}namespace acme {{ {landing} }} {extra} namespace {source} {{ {} }}",
        FORMS[a].1
    )
}

fn read<T: Send>(
    path: &Path,
    text: &str,
    compat: u8,
    visit: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> Option<T> {
    std::fs::write(path, text).unwrap();
    let args = [
        "-std=c++20".into(),
        "-fsyntax-only".into(),
        format!("-fclang-compat={compat}"),
        path.display().to_string(),
    ];
    let r = run_front_end("kiln++", &args, FrontEndOptions::default(), visit).unwrap();
    (r.errors == 0).then_some(r.value).flatten()
}

type Keys = Vec<(String, Option<Box<[u8]>>)>;
fn keys(fe: &FrontEnd<'_, '_>, plan: Option<&DeclIdentityMove<'_>>) -> Keys {
    let ast = fe.ast;
    let names = AstNames::for_keys(ast, fe.sm);
    let mut out = Vec::new();
    for d in ast.decls.ids() {
        let n = ast.decls.get(d);
        if n.name().is_empty()
            || ast.first(d) != d
            || ast.described_template(d).is_some()
            || matches!(n.kind(), K::Namespace | K::ParmVar | K::TemplateTypeParm | K::UsingShadow)
        {
            continue;
        }
        let name = names.decl_key(d);
        if !name.starts_with("acme::") && !name.starts_with("legacy::") {
            continue;
        }
        let key = plan
            .map_or_else(|| decl_identity_key(ast, fe.sm, d, None), |p| p.declaration_key(d).ok());
        out.push((format!("{:?} {}", n.kind(), name.replace("legacy::", "acme::")), key));
    }
    out.sort();
    out
}

fn plan(fe: &FrontEnd<'_, '_>, list: bool) -> Result<Keys, Error> {
    let ast = fe.ast;
    let names = AstNames::for_keys(ast, fe.sm);
    let ns = ast
        .decls
        .ids()
        .find(|&d| ast.decls.get(d).kind() == K::Namespace && names.decl_key(d) == "legacy")
        .unwrap();
    let moved = if list {
        ast.decls
            .ids()
            .filter(|&d| {
                ast.semantic_parent(d) == Some(ns)
                    && ast.described_template(d).is_none()
                    && !matches!(
                        ast.decls.get(d).kind(),
                        K::UsingShadow | K::ParmVar | K::TemplateTypeParm
                    )
            })
            .collect()
    } else {
        vec![ns]
    };
    DeclIdentityMove::new(ast, fe.sm, RENAME, &moved, &[]).map(|p| keys(fe, Some(&p)))
}

/// Each line in grid.txt gives the reach, selection, compatibility level,
/// arriving form and answers in FORMS order. Level 19 takes the diagonal.
/// a accepts, c clashes, r is redundant, t has different targets and i is
/// ambiguous. Uppercase means the edited program has errors.
#[test]
fn destination_grid() {
    let dir = scratch("destination-grid");
    let path = dir.join("unit.cpp");
    let mut rows = BTreeMap::<String, String>::new();
    let start = std::time::Instant::now();
    let mut count = 0;
    for reach in ["direct", "inline", "unnamed", "directive"] {
        for (a, &(arriving, _)) in FORMS.iter().enumerate() {
            for (b, &(existing, _)) in FORMS.iter().enumerate() {
                for compat in [22, 19] {
                    if compat == 19 && a != b {
                        continue;
                    }
                    let src = program(reach, "legacy", a, b);
                    let edited = program(reach, "acme", a, b);
                    let (whole, list) = read(&path, &src, compat, |fe| {
                        (plan(fe, false), (reach == "direct").then(|| plan(fe, true)))
                    })
                    .unwrap_or_else(|| panic!("bad input {src}"));
                    let after = read(&path, &edited, compat, |fe| keys(fe, None));
                    for (mode, result) in [("ns", Some(whole)), ("list", list)] {
                        let Some(r) = result else { continue };
                        count += 1;
                        let tag = format!("{reach} {mode} {compat} {} {}", arriving, existing);
                        let code = match r {
                            Ok(projected) => {
                                let parsed = after.as_ref().unwrap_or_else(|| {
                                    panic!("accepted invalid edit: {tag} {edited}")
                                });
                                assert_eq!(&projected, parsed, "{tag} {edited}");
                                unique(&projected, &tag);
                                'a'
                            }
                            Err(Error::DestinationCollision { kind: Collision::Clash, .. }) => {
                                if after.is_some() {
                                    assert!(allowed_clash(arriving, existing), "{tag} {edited}");
                                }
                                'c'
                            }
                            Err(Error::DestinationCollision {
                                kind: Collision::Redundant, ..
                            }) => 'r',
                            Err(Error::DestinationCollision {
                                kind: Collision::DifferentTargets,
                                ..
                            }) => 't',
                            Err(Error::DestinationAmbiguous { .. }) => 'i',
                            Err(err) => panic!("{tag}: {err:?}"),
                        };
                        let row = format!("{reach} {mode} {compat} {}", arriving);
                        rows.entry(row).or_default().push(if after.is_some() {
                            code
                        } else {
                            code.to_ascii_uppercase()
                        });
                    }
                }
            }
        }
    }
    let mut table = String::new();
    for (row, codes) in rows {
        writeln!(table, "{row:<34} {codes}").unwrap();
    }
    eprintln!("grid {count} {:?}", start.elapsed());
    assert_eq!(table, include_str!("grid.txt"));
}

/// Equal keys are allowed for repeated introductions only.
fn unique(keys: &Keys, tag: &str) {
    let mut seen = BTreeMap::new();
    for (name, key) in keys {
        let Some(key) = key else { continue };
        if let Some(other) = seen.insert(key, name) {
            assert!(other == name && name.starts_with("Using"), "{tag}: {other} and {name}");
        }
    }
}

/// These edits parse, yet either collapse two declarations into one or
/// fall outside the hiding rule. Other parseable clashes require review.
fn allowed_clash(a: &str, b: &str) -> bool {
    // Redeclarations of a function or alias template.
    let same = ["int-fn", "char-fn", "template-fn", "alias-template"];
    // A value introduced by an enumeration competes with another value or a callable.
    let values =
        ["template-fn", "using-int", "using-char", "using-var", "using-enum", "using-more"];
    // These kinds cannot hide a tag.
    let other = [
        "var-template",
        "class-template",
        "typedef",
        "alias",
        "alias-template",
        "concept",
        "ns-alias",
    ];
    (a == b && same.contains(&a))
        || (["enum", "anonymous"].contains(&a) && values.contains(&b))
        || (a == "using-tag" && other.contains(&b))
}
