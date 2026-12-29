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

pub(super) const BACK: NamespaceRename<'_> = NamespaceRename { from: &["acme"], to: &["legacy"] };
pub(super) const LEVELS: [u8; 2] = [19, 22];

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
    ("member function", "template <class T> struct M { void n(T (&t)[sizeof(%::k(T()))]); };"),
    (
        "member template",
        "template <class T> struct M { template <class U> auto n(U u) -> decltype(%::k(u)); };",
    ),
    (
        "specialization",
        "template <class T> auto f(T t) -> decltype(%::k(t)) { return %::k(t); } \
         inline int use() { return f(0); }",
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
    ("member return type", "template <class T> struct M { auto n(T u) -> decltype(in::k(u)); };"),
    ("dependent qualifier", "template <class T> auto f(T t) -> decltype(T::k(t));"),
];

/// Qualifiers that reach `k` by another route than its own namespace: the
/// route, and the signature through it (`%` is the moving namespace).
const ROUTES: &[(&str, &str, &str)] = &[
    ("alias", "namespace al = in;", "template <class T> auto f(T t) -> decltype(%al::k(t));"),
    (
        "using-declaration",
        "namespace u { using in::k; }",
        "template <class T> auto f(T t) -> decltype(%u::k(t));",
    ),
    (
        "inline namespace",
        "inline namespace v1 { template <class T> int j(T); }",
        "template <class T> auto f(T t) -> decltype(%j(t));",
    ),
];

/// A move and the names it is between.
const DIRECTIONS: [(&str, &str, NamespaceRename<'_>); 2] =
    [("legacy", "acme", RENAME), ("acme", "legacy", BACK)];

/// `text`, written for the move out of `legacy`, for a move out of `from`.
pub(super) fn facing(text: &str, from: &str) -> String {
    if from == "legacy" {
        return text.to_owned();
    }
    text.replace("legacy", "\0").replace("acme", "legacy").replace('\0', "acme")
}

/// A plan names the namespace or lists the declarations in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    Namespace,
    Listed,
}

pub(super) type Key = Result<Box<[u8]>, DeclIdentityMoveError>;

/// The declarations of every opening of `ns` and of the namespaces in it.
fn listed(ast: &Ast, ns: DeclId, out: &mut Vec<DeclId>) {
    for d in ast.redecls_of(ns).flat_map(|opening| ast.members(opening)) {
        match ast.decls.get(d).kind() {
            DeclKind::Namespace => listed(ast, d, out),
            DeclKind::UsingDirective | DeclKind::Empty => {}
            _ => out.push(d),
        }
    }
}

/// The entity whose key is compared: a partial specialization, the member
/// `n` of a class template, a specialization of `f`, else `f`.
pub(super) fn subject(ast: &Ast, ns: DeclId) -> DeclId {
    let named = |d: DeclId, what| {
        ast.decls.get(d).name().as_ident().is_some_and(|n| ast.symbols().as_str(n) == what)
    };
    let find = |is: &dyn Fn(DeclId) -> bool| ast.decls.ids().find(|&d| is(d));
    find(&|d| ast.partial_spec_info(d).is_some())
        .or_else(|| find(&|d| named(d, "n")))
        .or_else(|| find(&|d| named(d, "f") && ast.spec_info(d).is_some()))
        .unwrap_or_else(|| lookup(ast, ns, "f"))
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

/// Every form and route, in the namespace that moves.
pub(super) fn programs() -> Vec<String> {
    let forms = FORMS.iter().chain(UNQUALIFIED).flat_map(|f| spellings(f.1));
    let routes =
        ROUTES.iter().map(|(_, route, form)| format!("{route} {}", form.replace('%', "@::")));
    forms.chain(routes).map(|text| unit("legacy", &text)).collect()
}

/// `acme::in` has a `k` already, so a signature that names `in::k` would
/// find two there. The other forms name one template: a second one of its
/// name is an error, and the key is that of the entity.
#[test]
fn every_form_refuses_a_set_that_the_destination_adds_to() {
    let dir = scratch("wp6908-forms-held");
    let path = dir.join("unit.cpp");
    for ((name, form), compat) in FORMS.iter().flat_map(|f| LEVELS.map(|c| (f, c))) {
        let there = "namespace acme { namespace in { template <class T> int k(T *); } }\n";
        let text = format!("{there}{}", unit("legacy", &form.replace('%', "in")));
        let refused = form.contains("%::k");
        let bare = parse(&path, &text, compat, |fe| {
            let f = subject(fe.ast, lookup(fe.ast, fe.ast.tu, "legacy"));
            decl_identity_key_or_reason(fe.ast, fe.sm, f, Some(RENAME))
        });
        if refused {
            assert!(matches!(bare, Err(UnkeyableReason::UndecidedQualifier { .. })), "{name}");
        }
        // Merging does not take the body of a requires-expression that
        // belongs to the namespace, whatever it names: there is no plan.
        if form.contains(") requires requires") {
            continue;
        }
        let key = moved_key(&path, &text, compat, RENAME, everything(Plan::Namespace));
        if refused {
            let undecided = matches!(key, Err(DeclIdentityMoveError::UndecidedQualifier { .. }));
            assert!(undecided, "{name} {key:?}");
        } else {
            assert_eq!(key.ok(), bare.ok(), "{name}");
        }
    }
}

#[test]
fn a_qualified_name_moves_with_what_it_finds() {
    let dir = scratch("wp6908-forms");
    let path = dir.join("unit.cpp");
    for (name, form) in FORMS.iter().chain(UNQUALIFIED) {
        let mut texts = spellings(form).to_vec();
        texts.dedup();
        for (text, compat) in texts.iter().flat_map(|t| LEVELS.map(|c| (t, c))) {
            for (from, to, rename) in DIRECTIONS {
                let new = plain_key(&path, &unit(to, text), compat, to);
                let before = unit(from, text);
                assert_ne!(plain_key(&path, &before, compat, from), new, "{name}");
                for plan in [Plan::Namespace, Plan::Listed] {
                    let there = moved_key(&path, &before, compat, rename, everything(plan));
                    assert_eq!(there, new, "{name} {plan:?} {compat} {from} {text}");
                }
            }
        }
    }
}

/// A plan that lists declarations takes the using-declaration on the way
/// along, but does not say what becomes of the inline namespace.
#[test]
fn a_route_moves_with_the_namespace_that_holds_it() {
    let dir = scratch("wp6908-routes");
    let path = dir.join("unit.cpp");
    for ((name, route, form), compat) in ROUTES.iter().flat_map(|r| LEVELS.map(|c| (r, c))) {
        for (q, (from, to, rename)) in
            ["@::", "::@::"].iter().flat_map(|q| DIRECTIONS.map(|d| (q, d)))
        {
            let text = format!("{route} {}", form.replace('%', q));
            let new = plain_key(&path, &unit(to, &text), compat, to);
            let before = unit(from, &text);
            let whole = moved_key(&path, &before, compat, rename, everything(Plan::Namespace));
            assert_eq!(whole, new, "{name} {compat} {from}");
            let listed = moved_key(&path, &before, compat, rename, everything(Plan::Listed));
            if *name == "inline namespace" {
                let undecided =
                    matches!(listed, Err(DeclIdentityMoveError::UndecidedQualifier { .. }));
                assert!(undecided, "{name} {compat} {from}: {listed:?}");
            } else {
                assert_eq!(listed, new, "{compat} {from}");
            }
        }
    }
}

/// The edited unit keeps a library at the old path and `f` names that one:
/// another entity than the one that moved ([basic.def.odr]). Nor does the
/// edited unit, moved back whole, have the key it started from.
#[test]
fn a_name_left_at_the_old_path_is_another_entity() {
    let dir = scratch("wp6908-old-path");
    let path = dir.join("unit.cpp");
    let mut equal = Vec::new();
    let forms = FORMS.iter().map(|&(name, form)| (name, "", form.replace('%', "legacy::in")));
    let routes =
        ROUTES.iter().map(|&(name, route, form)| (name, route, form.replace('%', "legacy::")));
    for (name, route, form) in forms.chain(routes) {
        for ((from, to, rename), compat) in DIRECTIONS.iter().flat_map(|d| LEVELS.map(|c| (*d, c)))
        {
            let form = facing(&form, from);
            let before = unit(from, &format!("{route} {form}"));
            let left = format!("namespace {from} {{ {LIBRARY} {route} }}\n");
            let after = left + &unit(to, &format!("{route} {form}"));
            let new = plain_key(&path, &after, compat, to);
            let old = plain_key(&path, &before, compat, from);
            let reverse = NamespaceRename { from: rename.to, to: rename.from };
            for plan in [Plan::Namespace, Plan::Listed] {
                let back = moved_key(&path, &after, compat, reverse, everything(plan));
                if back == old {
                    equal.push((name, plan, compat, to));
                }
                let there = moved_key(&path, &before, compat, rename, everything(plan));
                assert!(there.is_ok() || !route.is_empty(), "{name} {plan:?}: {there:?}");
                if there == new {
                    equal.push((name, plan, compat, from));
                }
            }
        }
    }
    assert!(equal.is_empty(), "{equal:?}");
}

/// `T::k` names no namespace: another signature than one naming `in::k`.
#[test]
fn a_dependent_qualifier_is_not_a_namespace() {
    let dir = scratch("wp6908-dependent");
    let path = dir.join("unit.cpp");
    let form = |q: &str| format!("template <class T> auto f(T t) -> decltype({q}::k(t));");
    for ((from, to, rename), compat) in DIRECTIONS.iter().flat_map(|d| LEVELS.map(|c| (*d, c))) {
        for (one, other) in [("T", "in"), ("in", "T")] {
            let same = plain_key(&path, &unit(to, &form(one)), compat, to);
            let new = plain_key(&path, &unit(to, &form(other)), compat, to);
            for plan in [Plan::Namespace, Plan::Listed] {
                let before = unit(from, &form(one));
                let there = moved_key(&path, &before, compat, rename, everything(plan));
                assert_eq!(there, same);
                assert_ne!(there, new);
            }
        }
    }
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
                    name.is_some_and(|n| ["f", "R", "M", "use"].contains(&ast.symbols().as_str(n)))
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

/// The one using-declaration of the unit, keyed as the declaration (what it finds is
/// only in its qualifier) and through each shadow.
fn using_keys(
    path: &Path,
    text: &str,
    compat: u8,
    ns: &str,
    plan: Option<(NamespaceRename<'_>, Plan)>,
) -> Vec<Key> {
    parse(path, text, compat, |fe| {
        let ast = fe.ast;
        let ns = lookup(ast, ast.tu, ns);
        let mut selected = Vec::new();
        if let Some((_, plan)) = plan {
            selected = everything(plan)(ast, ns);
        }
        let plan = plan
            .map(|(rename, _)| DeclIdentityMove::new(ast, fe.sm, rename, &selected, &[]).unwrap());
        let using = ast.decls.ids().find(|&d| ast.decls.get(d).kind() == DeclKind::Using);
        let using = using.unwrap();
        assert_ne!(ast.using_shadows(using).len(), 0);
        std::iter::once(using)
            .chain(ast.using_shadows(using))
            .map(|d| plan.as_ref().map_or_else(|| Ok(plain(fe, d)), |p| p.declaration_key(d)))
            .collect()
    })
}

#[test]
fn a_using_declaration_moves_with_what_it_introduces() {
    const USES: &[&str] = &[
        "namespace u { using in::k; }",
        "namespace u { using @::in::k; }",
        "namespace u { using ::@::in::k; }",
        "namespace u { using al::k; }",
        "namespace u { using @::j::k; }",
        "namespace u { using al::sub::m; }",
        "namespace u { using @::over; }",
        "struct u : in::B { using in::B::m; };",
        "struct u : @::in::B { using @::in::B::m; };",
        "struct u : in::B { using al::B::m; };",
        "struct u : in::B { using in::Named::m; };",
        "struct u : @::in::T<int> { using @::in::T<int>::m; };",
    ];
    const TARGETS: &str = "namespace in { int k(int); template <class T> int k(T);
  namespace sub { int m(); }
  struct B { int m(); }; typedef B Named; template <class> struct T { int m(); }; }
namespace al = in;
inline namespace v1 { namespace j { int k(int); } int over(int); }
int over(char);
";
    let dir = scratch("wp6908-using");
    let path = dir.join("unit.cpp");
    let library = |ns: &str| format!("namespace {ns} {{ {TARGETS} }}\n");
    for (using, compat) in USES.iter().flat_map(|u| LEVELS.map(|c| (u, c))) {
        let user = |ns: &str, target: &str| {
            format!("namespace {ns} {{ {} }}\n", using.replace('@', target))
        };
        let before = library("legacy") + &user("legacy", "legacy");
        let after = library("acme") + &user("acme", "acme");
        let old = using_keys(&path, &before, compat, "legacy", None);
        let new = using_keys(&path, &after, compat, "acme", None);
        for plan in [Plan::Namespace, Plan::Listed] {
            let there = using_keys(&path, &before, compat, "legacy", Some((RENAME, plan)));
            assert_eq!(there, new, "{using} {plan:?} {compat}");
            let back = using_keys(&path, &after, compat, "acme", Some((BACK, plan)));
            assert_eq!(back, old, "{using} {plan:?} {compat} back");
        }
        if using.contains('@') {
            let left = library("legacy") + &library("acme") + &user("acme", "legacy");
            let left = using_keys(&path, &left, compat, "acme", None);
            for plan in [Plan::Namespace, Plan::Listed] {
                let there = using_keys(&path, &before, compat, "legacy", Some((RENAME, plan)));
                for (a, b) in there.iter().zip(&left) {
                    assert_ne!(a, b, "{using} {plan:?} {compat}");
                }
            }
        }
    }
}

/// The key leaves out `legacy::`, which only repeats the parent of `in`, so
/// it is no matter that the map gives it no destination.
#[test]
fn a_parent_above_the_source_path_does_not_refuse_a_using_declaration() {
    const INNER: NamespaceRename<'_> =
        NamespaceRename { from: &["legacy", "in"], to: &["acme", "in"] };
    let dir = scratch("wp6908-using-parent");
    let path = dir.join("unit.cpp");
    let text = "namespace legacy { namespace in { int k(int); } }
namespace keep { using legacy::in::k; }\n";
    for compat in LEVELS {
        let new = parse(&path, &text.replace("legacy", "acme"), compat, |fe| {
            plain(fe, lookup(fe.ast, lookup(fe.ast, fe.ast.tu, "keep"), "k"))
        });
        parse(&path, text, compat, |fe| {
            let ast = fe.ast;
            let shadow = lookup(ast, lookup(ast, ast.tu, "keep"), "k");
            let ns = lookup(ast, lookup(ast, ast.tu, "legacy"), "in");
            for moved in [ns, lookup(ast, ns, "k")] {
                let plan = DeclIdentityMove::new(ast, fe.sm, INNER, &[moved], &[]).unwrap();
                assert_eq!(plan.declaration_key(shadow).as_ref(), Ok(&new));
            }
            let renamed = decl_identity_key_or_reason(ast, fe.sm, shadow, Some(INNER));
            assert_eq!(renamed.as_ref(), Ok(&new));
        });
    }
}

/// Each shadow of a split overload set is introduced by its own
/// using-declaration after the edit; the one declaration has no key.
#[test]
fn a_using_declaration_of_a_split_set_is_placed_per_shadow() {
    let dir = scratch("wp6908-using-split");
    let path = dir.join("unit.cpp");
    let before = "namespace legacy { namespace in { int k(int); int k(char); }
namespace u { using in::k; } }\n";
    let after = "namespace legacy { namespace in { int k(char); } }
namespace acme { namespace in { int k(int); }
namespace u { using acme::in::k; using legacy::in::k; } }\n";
    for compat in LEVELS {
        let there = parse(&path, before, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let user = lookup(ast, legacy, "u");
            let using = ast.members(user).find(|&d| ast.decls.get(d).kind() == DeclKind::Using);
            let using = using.unwrap();
            let shadows: Vec<DeclId> = ast.using_shadows(using).collect();
            let first = ast.strip_shadow(shadows[0]);
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[first, using], &[]).unwrap();
            assert!(matches!(
                plan.declaration_key(using),
                Err(DeclIdentityMoveError::UndecidedQualifier { .. })
            ));
            shadows.iter().map(|&s| plan.declaration_key(s).unwrap()).collect::<Vec<_>>()
        });
        let new = parse(&path, after, compat, |fe| {
            let ast = fe.ast;
            let user = lookup(ast, lookup(ast, ast.tu, "acme"), "u");
            let usings = ast.members(user).filter(|&d| ast.decls.get(d).kind() == DeclKind::Using);
            usings.flat_map(|u| ast.using_shadows(u)).map(|s| plain(fe, s)).collect::<Vec<_>>()
        });
        assert_eq!(there, new, "{compat}");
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
        let forms = FORMS.iter().chain(UNQUALIFIED).map(|&(n, f)| (n, f.replace('%', "in")));
        let routes = ROUTES
            .iter()
            .map(|&(n, route, form)| (n, format!("{route} {}", form.replace('%', "@::"))));
        for (name, form) in forms.chain(routes) {
            assert!(seen.insert(name));
            let text = unit("legacy", &form);
            write!(out, "{name}\t").unwrap();
            for b in &plain_key(&path, &text, compat, "legacy").unwrap() {
                write!(out, "{b:02x}").unwrap();
            }
            out.push('\n');
        }
        assert_eq!(out, include_str!("qualified.tsv"), "{compat}");
    }
}
