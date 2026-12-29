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

/// Why a plan is refused although the edited program parses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// Two entities of the source are one entity in the edited program.
    TwoIntoOne,
    /// The language rejects the edited program, this front end does not.
    ParserGap,
}

/// The code of an answer, checked against the edited program.
fn code(
    result: Result<Keys, Error>,
    after: Option<&Keys>,
    class: Option<Class>,
    tag: &str,
) -> char {
    let (code, one) = match result {
        Ok(projected) => {
            assert_eq!(class, None, "{tag}: listed, and accepted");
            // The claim. It says nothing about an edit with errors.
            if let Some(parsed) = after {
                assert_eq!(&projected, parsed, "{tag}");
                unique(&projected, tag);
            }
            ('a', false)
        }
        Err(Error::DestinationCollision { kind: Collision::Clash, .. }) => ('c', false),
        Err(Error::DestinationCollision { kind: Collision::OneEntity(_), .. }) => ('o', true),
        Err(Error::DestinationAmbiguous { .. }) => ('i', false),
        Err(Error::DestinationInlineMismatch { .. }) => ('n', false),
        Err(err) => panic!("{tag}: {err:?}"),
    };
    if after.is_none() {
        assert_eq!(class, None, "{tag}: listed, and the edited program has errors");
        assert!(!one, "{tag}: no one entity in an edited program with errors");
        return code.to_ascii_uppercase();
    }
    if code != 'a' {
        let class =
            class.unwrap_or_else(|| panic!("{tag}: refused, and the edited program parses"));
        assert_eq!(one, class == Class::TwoIntoOne, "{tag}");
    }
    code
}

/// Each row of grid.txt gives the reach, selection, compatibility level,
/// arriving form and answers in FORMS order. Level 19 takes the diagonal.
/// Below them are the path rows. `a` accepts, `c` clashes, `o` is one entity, `i` is
/// ambiguous and `n` differs in `inline`. Uppercase means the edited
/// program has errors. The head counts the codes of each reach.
#[test]
fn destination_grid() {
    let start = std::time::Instant::now();
    let reaches = ["direct", "inline", "unnamed", "directive"];
    let parts = std::thread::scope(|s| {
        let parts = reaches.map(|reach| s.spawn(move || name_rows(reach)));
        parts.map(|p| p.join().unwrap())
    });
    let mut head = String::new();
    let mut table = String::new();
    let mut count = 0;
    for (reach, rows) in reaches.into_iter().zip(parts) {
        let mut codes = BTreeMap::<char, usize>::new();
        for (row, answers) in rows {
            writeln!(table, "{row:<34} {answers}").unwrap();
            for c in answers.chars() {
                *codes.entry(c).or_default() += 1;
            }
        }
        // Only a member of the destination itself can refuse a name.
        if reach != "direct" {
            assert!(codes.keys().all(|c| "aA".contains(*c)), "{reach}: {codes:?}");
        }
        count += codes.values().sum::<usize>();
        writeln!(head, "{reach}: {}", counts(&codes)).unwrap();
    }
    let paths = path_rows();
    let mut codes = BTreeMap::new();
    for (_, c) in &paths {
        *codes.entry(*c).or_default() += 1;
    }
    count += paths.len();
    writeln!(head, "path: {}", counts(&codes)).unwrap();
    for (row, c) in paths {
        writeln!(table, "path {row:<29} {c}").unwrap();
    }
    eprintln!("grid {count} {:?}", start.elapsed());
    let table = format!("{head}\n{table}");
    if let Some(out) = std::env::var_os("KILN_GRID_OUT") {
        std::fs::write(out, &table).unwrap();
    }
    assert_eq!(table, include_str!("grid.txt"));
}

fn counts(codes: &BTreeMap<char, usize>) -> String {
    codes.iter().map(|(c, n)| format!("{c} {n}")).collect::<Vec<_>>().join(", ")
}

/// The answers for the names that `acme` has through `reach`.
fn name_rows(reach: &str) -> BTreeMap<String, String> {
    let dir = scratch(&format!("destination-grid-{reach}"));
    let path = dir.join("unit.cpp");
    let mut rows = BTreeMap::<String, String>::new();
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
                let class = (reach == "direct").then(|| refusal_class(arriving, existing));
                for (mode, result) in [("ns", Some(whole)), ("list", list)] {
                    let Some(r) = result else { continue };
                    let tag = format!("{reach} {mode} {compat} {arriving} {existing}: {edited}");
                    let c = code(r, after.as_ref(), class.flatten(), &tag);
                    rows.entry(format!("{reach} {mode} {compat} {arriving}")).or_default().push(c);
                }
            }
        }
    }
    rows
}

/// What `acme` holds under the name `d` of an arriving namespace, or on
/// the way to it.
const PATHS: &[(&str, &str)] = &[
    ("nothing", ""),
    ("namespace", "namespace d { int p; }"),
    ("inline-namespace", "inline namespace d { int p; }"),
    ("in-inline-namespace", "inline namespace v { namespace d { int p; } }"),
    ("in-both", "namespace d { int p; } inline namespace v { namespace d { int q0; } }"),
    ("through-directive", "namespace w { namespace d { int p; } } using namespace w;"),
    ("var", "int d;"),
    ("ns-alias", "namespace d = o;"),
    ("using-var", "using v1::d;"),
    ("var-in-inline", "inline namespace v { int d; }"),
    ("var-through-directive", "namespace w { int d; } using namespace w;"),
    ("friend", "struct H { friend void d(); };"),
    ("block-extern", "void g() { extern int d; }"),
];

/// One answer for each entry of [`PATHS`] and kind of arriving namespace.
fn path_rows() -> Vec<(String, char)> {
    let dir = scratch("destination-grid-path");
    let path = dir.join("unit.cpp");
    let mut rows = Vec::new();
    for (tag, there) in PATHS {
        for (kind, arriving) in [("plain", "namespace d"), ("inline", "inline namespace d")] {
            let text = |source: &str| {
                format!(
                    "namespace o {{}} namespace v1 {{ int d; }} namespace acme {{ {there} }} \
                     namespace {source} {{ {arriving} {{ int q; }} }}"
                )
            };
            for compat in [22, 19] {
                let result = read(&path, &text("legacy"), compat, |fe| plan(fe, false)).unwrap();
                let after = read(&path, &text("acme"), compat, |fe| keys(fe, None));
                let row = format!("{compat} {kind} {tag}");
                // The members of the arriving namespace become members of
                // another one than the path names.
                let elsewhere = *tag == "in-inline-namespace" && kind == "plain";
                let c = if elsewhere {
                    assert!(matches!(result, Err(Error::DestinationAmbiguous { .. })), "{row}");
                    let after = after.unwrap();
                    assert!(after.iter().any(|(n, _)| n == "Var acme::v::d::q"), "{after:?}");
                    'i'
                } else {
                    code(result, after.as_ref(), None, &row)
                };
                rows.push((row, c));
            }
        }
    }
    rows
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

/// The written list of the direct pairs that are refused although the
/// edited program parses. Every other such pair fails the test.
fn refusal_class(a: &str, b: &str) -> Option<Class> {
    // Redeclarations.
    let same =
        ["int-fn", "char-fn", "template-fn", "typedef", "alias", "alias-template", "ns-alias"];
    if a == b && same.contains(&a) {
        return Some(Class::TwoIntoOne);
    }
    // [basic.scope.scope] An enumerator conflicts with another value or a
    // function of its scope.
    let values =
        ["template-fn", "using-int", "using-char", "using-var", "using-enum", "using-more"];
    // None of these can stand beside a class of the same name.
    let other = [
        "var-template",
        "class-template",
        "typedef",
        "alias",
        "alias-template",
        "concept",
        "ns-alias",
    ];
    (["enum", "anonymous"].contains(&a) && values.contains(&b)
        || a == "using-tag" && other.contains(&b))
    .then_some(Class::ParserGap)
}
