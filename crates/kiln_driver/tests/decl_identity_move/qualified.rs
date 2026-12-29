//! Namespace qualifiers of unresolved lookups in a moved signature
//! ([namespace.qual], [temp.over.link]; spec/ast.md §18.12.9, WP-6908).

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_ast::{Ast, DeclId};
use kiln_driver::{NoKeyReason, UnkeyableReason, decl_identity_key_or_reason};

use super::{
    DeclIdentityMove, DeclIdentityMoveError, NamespaceRename, RENAME, lookup, parse, plain, scratch,
};

const BACK: NamespaceRename<'_> = NamespaceRename { from: &["acme"], to: &["legacy"] };
const LEVELS: [u8; 2] = [19, 22];

/// What the qualified names below find. `@` is the moving namespace.
const LIBRARY: &str = "namespace in {
  template <class T> constexpr int k(T) { return 7; }
  template <class T> constexpr bool v = true;
  template <class T> concept C = true;
  template <class T> struct X { static int s(T); typedef T type; };
}
template <int> struct A {};
";

/// Signatures naming `in::k` and its neighbours; `%` is the qualifier `in`.
const FORMS: &[(&str, &str)] = &[
    ("decltype", "template <class T> auto f(T t) -> decltype(%::k(t)) { return %::k(t); }"),
    ("arguments", "template <class T> auto f(T t) -> decltype(%::k<T>(t));"),
    ("address", "template <class T> auto f(T t) -> decltype(&%::k<T>);"),
    ("parameter type", "template <class T, decltype(%::k(T())) = 0> void f(T t);"),
    ("head requires", "template <class T> requires (sizeof(%::k(T())) > 1) void f(T t);"),
    ("trailing requires", "template <class T> void f(T t) requires requires { %::k(t); };"),
    ("variable template", "template <class T> requires %::v<T> void f(T t);"),
    (
        "alias template",
        "template <class T> using R = decltype(%::k(T())); template <class T> R<T> f(T t);",
    ),
    ("array bound", "template <class T> void f(T (&t)[sizeof(%::k(T()))]);"),
    ("template argument", "template <class T> void f(A<sizeof(%::k(T()))>);"),
    ("concept", "template <class T> requires %::C<T> void f(T t);"),
    ("class member", "template <class T> auto f(T t) -> decltype(%::X<T>::s(t));"),
    ("member type", "template <class T> typename %::X<T>::type f(T t);"),
    (
        "partial specialization",
        "template <class T, class = void> struct f {}; \
         template <class T> struct f<T, decltype(%::k(T()))> {};",
    ),
];

/// Names that do not reach the key, or that it writes without a qualifier.
const UNQUALIFIED: &[(&str, &str)] = &[
    ("noexcept", "template <class T> void f(T t) noexcept(noexcept(in::k(t)));"),
    ("default argument", "template <class T, class = decltype(in::k(T()))> void f(T t);"),
    (
        "unqualified",
        "template <class T> int j(T); template <class T> auto f(T t) -> decltype(j(t));",
    ),
    (
        "ordinary function",
        "namespace in { int j(int); } template <class T> auto f(T t) -> decltype(in::j(1));",
    ),
    ("no trailing return", "template <class T> int f(T t) { return in::k(t); }"),
    ("dependent qualifier", "template <class T> auto f(T t) -> decltype(T::k(t));"),
];

/// Qualifiers that reach `k` by another route than its own namespace.
const ROUTES: &[(&str, &str)] = &[
    ("alias", "namespace al = in; template <class T> auto f(T t) -> decltype(al::k(t));"),
    (
        "using-declaration",
        "namespace u { using in::k; } template <class T> auto f(T t) -> decltype(u::k(t));",
    ),
    (
        "inline namespace",
        "inline namespace v1 { template <class T> int j(T); } \
         template <class T> auto f(T t) -> decltype(@::j(t));",
    ),
];

/// A plan names the namespace or lists the declarations in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    Namespace,
    Listed,
}

type Key = Result<Box<[u8]>, DeclIdentityMoveError>;

fn listed(ast: &Ast, ns: DeclId, out: &mut Vec<DeclId>) {
    for d in ast.members(ns) {
        match ast.decls.get(d).kind() {
            DeclKind::Namespace => listed(ast, d, out),
            DeclKind::UsingDirective | DeclKind::Empty => {}
            _ => out.push(d),
        }
    }
}

/// The entity whose key is compared: `f`, or its partial specialization.
fn subject(ast: &Ast, ns: DeclId) -> DeclId {
    let partial = ast.decls.ids().find(|&d| ast.partial_spec_info(d).is_some());
    partial.unwrap_or_else(|| lookup(ast, ns, "f"))
}

fn plain_key(path: &Path, text: &str, compat: u8, ns: &str) -> Key {
    parse(path, text, compat, |fe| Ok(plain(fe, subject(fe.ast, lookup(fe.ast, fe.ast.tu, ns)))))
}

fn moved_key(
    path: &Path,
    text: &str,
    compat: u8,
    rename: NamespaceRename<'_>,
    select: impl FnOnce(&Ast, DeclId) -> Vec<DeclId> + Send,
) -> Key {
    parse(path, text, compat, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, rename.from[0]);
        DeclIdentityMove::new(ast, fe.sm, rename, &select(ast, ns), &[])?
            .declaration_key(subject(ast, ns))
    })
}

fn everything(plan: Plan) -> impl FnOnce(&Ast, DeclId) -> Vec<DeclId> + Send {
    move |ast, ns| {
        let mut out = vec![ns];
        if plan == Plan::Listed {
            out.clear();
            listed(ast, ns, &mut out);
        }
        out
    }
}

fn unit(ns: &str, form: &str) -> String {
    format!("namespace @ {{ {LIBRARY} {form} }}\n").replace('@', ns)
}

/// `form` with its qualifier spelled relative to `@`, from the global
/// namespace, and absolutely.
fn spellings(form: &str) -> [String; 3] {
    ["in", "@::in", "::@::in"].map(|q| form.replace('%', q))
}

#[test]
fn a_qualified_name_moves_with_what_it_finds() {
    let dir = scratch("wp6908-forms");
    let path = dir.join("unit.cpp");
    let all = FORMS.iter().chain(UNQUALIFIED).chain(ROUTES);
    for (name, form) in all {
        let mut texts = spellings(form).to_vec();
        texts.dedup();
        for (text, compat) in texts.iter().flat_map(|t| LEVELS.map(|c| (t, c))) {
            let (before, after) = (unit("legacy", text), unit("acme", text));
            let old = plain_key(&path, &before, compat, "legacy");
            let new = plain_key(&path, &after, compat, "acme");
            assert_ne!(old, new, "{name}");
            for plan in [Plan::Namespace, Plan::Listed] {
                let there = moved_key(&path, &before, compat, RENAME, everything(plan));
                assert_eq!(there, new, "{name} {plan:?} {compat} {text}");
                let back = moved_key(&path, &after, compat, BACK, everything(plan));
                assert_eq!(back, old, "{name} {plan:?} {compat} back {text}");
            }
        }
    }
}

/// The edited unit keeps a library at the old path and `f` names that one:
/// another entity than the one that moved ([basic.def.odr]).
#[test]
fn a_name_left_at_the_old_path_is_another_entity() {
    let dir = scratch("wp6908-old-path");
    let path = dir.join("unit.cpp");
    let mut equal = Vec::new();
    for (name, form) in FORMS {
        for compat in LEVELS {
            let before = unit("legacy", &form.replace('%', "legacy::in"));
            let after = format!("namespace legacy {{ {LIBRARY} }}\n")
                + &unit("acme", &form.replace('%', "legacy::in"));
            let new = plain_key(&path, &after, compat, "acme");
            for plan in [Plan::Namespace, Plan::Listed] {
                let there = moved_key(&path, &before, compat, RENAME, everything(plan));
                assert!(there.is_ok(), "{name} {plan:?}: {there:?}");
                if there == new {
                    equal.push((*name, plan, compat));
                }
            }
        }
    }
    assert!(equal.is_empty(), "{equal:?}");
}

/// Only `f` moves: its qualifier keeps naming the library that stays.
#[test]
fn a_name_that_stays_keeps_its_qualifier() {
    let dir = scratch("wp6908-stays");
    let path = dir.join("unit.cpp");
    for ((name, form), compat) in FORMS.iter().flat_map(|f| LEVELS.map(|c| (f, c))) {
        let text = form.replace('%', "legacy::in").replace("A<", "legacy::A<");
        let split = format!("namespace legacy {{ {LIBRARY} }}\nnamespace acme {{ {text} }}\n");
        let copy = split.replace("legacy::in", "acme::in");
        let copy = format!("namespace acme {{ {LIBRARY} }}\n{copy}");
        let whole = format!("namespace legacy {{ {LIBRARY} }}\nnamespace legacy {{ {text} }}\n");
        let own = |ast: &Ast, ns: DeclId| -> Vec<DeclId> {
            ast.members(ns)
                .filter(|&d| {
                    let name = ast.decls.get(d).name().as_ident();
                    name.is_some_and(|n| ["f", "R"].contains(&ast.symbols().as_str(n)))
                })
                .collect()
        };
        let there = moved_key(&path, &whole, compat, RENAME, own);
        assert_eq!(there, plain_key(&path, &split, compat, "acme"), "{name} {compat}");
        assert_ne!(there, plain_key(&path, &copy, compat, "acme"), "{name} {compat}");
        let back = moved_key(&path, &split, compat, BACK, own);
        assert_eq!(back, plain_key(&path, &whole, compat, "legacy"), "{name} {compat} back");
    }
}

/// Marks the lines whose declarations [`undecided`] selects.
const MOVES: &str = "// moves";

/// The refusal names the namespace and the name of the qualified name.
fn undecided(path: &Path, text: &str, ns: &str, name: &str) {
    for compat in LEVELS {
        parse(path, text, compat, |fe| {
            let ast = fe.ast;
            let mut all = Vec::new();
            listed(ast, lookup(ast, ast.tu, "legacy"), &mut all);
            let select: Vec<DeclId> = all
                .iter()
                .copied()
                .filter(|&d| {
                    let at = ast.decl_extents.get(d).unwrap().name.lo;
                    let (_, at) = fe.sm.offset_of(at).unwrap();
                    text[at as usize..].lines().next().unwrap().ends_with(MOVES)
                })
                .collect();
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &select, &[]).unwrap();
            let f = lookup(ast, lookup(ast, ast.tu, "legacy"), "f");
            let Err(DeclIdentityMoveError::UndecidedQualifier { ns: at, name: what }) =
                plan.declaration_key(f)
            else {
                panic!("{:?}", plan.declaration_key(f))
            };
            assert_eq!(ast.symbols().as_str(ast.decls.get(at).name().as_ident().unwrap()), ns);
            assert_eq!(what, DeclName::ident(ast.symbols().get(name).unwrap()));
        });
    }
}

#[test]
fn a_split_overload_set_refuses_the_key() {
    let dir = scratch("wp6908-split");
    let path = dir.join("unit.cpp");
    let text = "namespace legacy { namespace in {
template <class T> int k(T);   // moves
template <class T> int k(T *);
}
template <class T> auto f(T t) -> decltype(in::k(t)); // moves
}
";
    undecided(&path, text, "in", "k");
}

/// The plan does not say whether the using-directive goes with `k`.
#[test]
fn a_using_directive_does_not_place_a_qualifier() {
    let dir = scratch("wp6908-directive");
    let path = dir.join("unit.cpp");
    let text = "namespace legacy { namespace in {
template <class T> int k(T);   // moves
}
namespace u { using namespace in; }
template <class T> auto f(T t) -> decltype(u::k(t)); // moves
}
";
    undecided(&path, text, "u", "k");
    let whole = text.replace("legacy", "acme");
    for compat in LEVELS {
        assert_eq!(
            moved_key(&path, text, compat, RENAME, everything(Plan::Namespace)),
            plain_key(&path, &whole, compat, "acme"),
        );
    }
}

/// `legacy` has no path under the map; its inline namespace moves away.
#[test]
fn an_enclosing_qualifier_of_a_moving_inline_namespace_refuses_the_key() {
    const INNER: NamespaceRename<'_> =
        NamespaceRename { from: &["legacy", "v1"], to: &["acme", "v1"] };
    let dir = scratch("wp6908-inline");
    let path = dir.join("unit.cpp");
    let text = "namespace legacy { inline namespace v1 { template <class T> int k(T); }
template <class T> auto f(T t) -> decltype(legacy::k(t)); }\n";
    for compat in LEVELS {
        parse(&path, text, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let (v1, f) = (lookup(ast, ns, "v1"), lookup(ast, ns, "f"));
            let name = DeclName::ident(ast.symbols().get("k").unwrap());
            let plan = DeclIdentityMove::new(ast, fe.sm, INNER, &[v1], &[]).unwrap();
            assert_eq!(
                plan.declaration_key(f),
                Err(DeclIdentityMoveError::UndecidedQualifier { ns, name })
            );
            let why = decl_identity_key_or_reason(ast, fe.sm, f, Some(INNER)).unwrap_err();
            assert_eq!(why, UnkeyableReason::UndecidedQualifier { ns, name });
            assert_eq!(NoKeyReason::from(why), NoKeyReason::UndecidedQualifier { ns, name });
        });
    }
}

/// The bytes without a map are the protocol as of 895f2ab06.
#[test]
fn keys_without_a_move_keep_their_bytes() {
    let dir = scratch("wp6908-bytes");
    let path = dir.join("unit.cpp");
    for compat in LEVELS {
        let mut out = String::new();
        let mut seen = HashSet::new();
        for (name, form) in FORMS.iter().chain(UNQUALIFIED).chain(ROUTES) {
            assert!(seen.insert(name));
            let text = unit("legacy", &form.replace('%', "in"));
            write!(out, "{name}\t").unwrap();
            for b in &plain_key(&path, &text, compat, "legacy").unwrap() {
                write!(out, "{b:02x}").unwrap();
            }
            out.push('\n');
        }
        assert_eq!(out, include_str!("qualified.tsv"), "{compat}");
    }
}
