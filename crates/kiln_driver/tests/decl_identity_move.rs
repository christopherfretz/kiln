//! Selective namespace correspondence ([basic.scope.scope], [namespace.def],
//! [namespace.udecl], [temp.over.link], [dcl.spec.auto.general], [temp.spec],
//! [temp.friend]).

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use kiln_ast::lookup::{LookupKind, NsLookupResult};
use kiln_ast::names::DeclName;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{RefLookup, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_driver::DestinationCollisionKind::Clash;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, FrontEndReport, run_front_end};
use kiln_driver::{
    DeclIdentityMove, DeclIdentityMoveError, DefinitionCandidates, NamespaceRename,
    decl_identity_key, definition_candidate_row, definition_candidates,
    definition_candidates_after_move,
};
use kiln_source::Span;
use scratch::scratch;

const RENAME: NamespaceRename<'_> = NamespaceRename { from: &["legacy"], to: &["acme"] };

fn with_stays_checked<'a>(
    fe: &'a FrontEnd<'_, '_>,
    rename: NamespaceRename<'a>,
    moved: &[DeclId],
    stays: &[DeclId],
    retained: &[DeclId],
) -> Result<DeclIdentityMove<'a>, DeclIdentityMoveError> {
    let now = DeclIdentityMove::with_stays(fe.ast, fe.sm, rename, moved, stays, retained);
    let old = DeclIdentityMove::with_stays_refusing_unnamed(
        fe.ast, fe.sm, rename, moved, stays, retained,
    );
    let selectable = DeclIdentityMove::with_stays_selectable_retained(
        fe.ast, fe.sm, rename, moved, stays, retained,
    );
    match (&old, &selectable) {
        (Err(DeclIdentityMoveError::StayInUnnamedNamespace(_)), _) => {}
        (Ok(a), Ok(b)) => assert!(a.same_placement(b), "placement changed without an unnamed stay"),
        (Err(a), Err(b)) => assert_eq!(a, b),
        _ => panic!(
            "answer changed without an unnamed stay: {:?} / {:?}",
            old.err(),
            selectable.err()
        ),
    }
    match (&selectable, &now) {
        (Err(DeclIdentityMoveError::InvalidRetainedSpecialization(_)), _) => {}
        (Ok(a), Ok(b)) => assert!(a.same_placement(b), "placement changed for an accepted plan"),
        (Err(a), Err(b)) => assert_eq!(a, b),
        _ => panic!("answer changed for selectable entries: {selectable:?} / {now:?}"),
    }
    now
}

fn parse<T: Send>(
    path: &Path,
    text: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let report = parse_report(path, text, compat, check);
    assert_eq!(report.errors, 0, "{:?} in {}", report.first_error, path.display());
    report.value.unwrap()
}

fn parse_report<T: Send>(
    path: &Path,
    text: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> FrontEndReport<T> {
    std::fs::write(path, text).unwrap();
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    run_front_end("kiln++", &args, opts, check).unwrap()
}

fn lookup(ast: &Ast, owner: DeclId, name: &str) -> DeclId {
    ast.lookup_local(owner, DeclName::ident(ast.symbols().get(name).unwrap()))
        .single()
        .unwrap_or_else(|| panic!("{name} in {owner:?}"))
}

fn plain(fe: &FrontEnd<'_, '_>, d: DeclId) -> Box<[u8]> {
    decl_identity_key(fe.ast, fe.sm, d, None).unwrap_or_else(|| panic!("key for {d:?}"))
}

fn call_row(fe: &FrontEnd<'_, '_>, text: &str, suffix: &str) -> WrittenRefId {
    let lo = u32::try_from(text.find(suffix).unwrap()).unwrap();
    let name_len = u32::try_from(suffix.find('(').unwrap()).unwrap();
    let file = fe.main_file.unwrap();
    definition_candidate_row(
        fe.ast,
        Span { lo: fe.sm.loc(file, lo), hi: fe.sm.loc(file, lo + name_len) },
    )
    .unwrap()
    .unwrap()
}

fn closed_keys(result: DefinitionCandidates) -> Vec<Box<[u8]>> {
    let DefinitionCandidates::Closed(candidates) = result else { panic!("{result:?}") };
    let mut keys: Vec<_> = candidates
        .into_iter()
        .map(|candidate| {
            assert_eq!(candidate.how, RefLookup::Qualified);
            assert_eq!(candidate.decl_key, candidate.found_key);
            candidate.decl_key
        })
        .collect();
    keys.sort_unstable();
    assert!(keys.windows(2).all(|pair| pair[0] != pair[1]));
    keys
}

// Reduced from a downstream comparison of a qualified template overload set.
const BEFORE: &str = "
namespace legacy {
  struct Stay {};
  template<class T> int f(T, Stay);
  template<class T> int f(T*, Stay);
  template<class U> int f(U, Stay);
}
template<class T> int probe(T x, legacy::Stay y) { return legacy::f(x, y); }
";
const AFTER: &str = "
namespace legacy { struct Stay {}; }
namespace acme {
  template<class T> int f(T, legacy::Stay);
  template<class T> int f(T*, legacy::Stay);
}
template<class T> int probe(T x, legacy::Stay y) { return acme::f(x, y); }
";

#[test]
fn closed_overloads_move_without_moving_the_signature_type() {
    let dir = scratch("identity-split-overloads");
    let path = dir.join("test.cpp");
    for compat in [19, 22] {
        let (projected, wide) = parse(&path, BEFORE, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let stay = lookup(ast, ns, "Stay");
            let overloads = ast.lookup_local(ns, DeclName::ident(ast.symbols().get("f").unwrap()));
            let ids = overloads.to_vec();
            assert_eq!(ids.len(), 2);
            assert!(ids.iter().any(|&d| ast.first(d) != d));
            let movement = DeclIdentityMove::new(ast, fe.sm, RENAME, &ids, &[]).unwrap();
            assert_eq!(movement.entity_key(stay).unwrap(), plain(fe, stay));
            for &d in &ids {
                assert_eq!(movement.entity_key(d), movement.entity_key(ast.first(d)));
            }
            let id = call_row(fe, BEFORE, "f(x, y)");
            let projected = closed_keys(definition_candidates_after_move(&movement, id).unwrap());
            let wide = closed_keys(definition_candidates(ast, fe.sm, id, Some(RENAME)).unwrap());
            assert_eq!((projected.len(), wide.len()), (2, 2));
            assert_ne!(projected, wide);
            (projected, wide)
        });
        let unprojected = |fe: &FrontEnd<'_, '_>, text| {
            closed_keys(
                definition_candidates(fe.ast, fe.sm, call_row(fe, text, "f(x, y)"), None).unwrap(),
            )
        };
        assert_eq!(projected, parse(&path, AFTER, compat, |fe| unprojected(fe, AFTER)));
        let all = BEFORE.replace("legacy", "acme");
        assert_eq!(wide, parse(&path, &all, compat, |fe| unprojected(fe, &all)));
    }
}

#[test]
fn declared_return_placeholders_survive_definition_and_instantiation() {
    let dir = scratch("identity-return-placeholders");
    let declaration = dir.join("declaration.hpp");
    let definition = dir.join("definition.hpp");
    let before = dir.join("before.cpp");
    let after = dir.join("after.cpp");
    let concepts = "template<class T, class U> concept Tag = true;\n\
                    template<class T, class U> concept OtherTag = true;\n";
    std::fs::write(dir.join("concepts.hpp"), concepts).unwrap();
    let pattern = |ret: &str, param: &str| {
        format!("namespace legacy {{ template<class {param}> {ret} f({param}); }}\n")
    };
    let key = |fe: &FrontEnd<'_, '_>| {
        let ast = fe.ast;
        let f = lookup(ast, lookup(ast, ast.tu, "legacy"), "f");
        let k = plain(fe, f);
        assert_eq!(k, plain(fe, ast.first(f)));
        let pattern = ast.template_info(f).unwrap().pattern.unwrap();
        if let Some(definition) = ast.definition(pattern) {
            assert_eq!(k, plain(fe, ast.described_template(definition).unwrap()));
        }
        k
    };
    for compat in [19, 22] {
        let mut keys = Vec::new();
        for placeholder in
            ["auto", "decltype(auto)", "Tag<int> auto", "Tag<long> auto", "OtherTag<int> auto"]
        {
            std::fs::write(&declaration, pattern(placeholder, "T")).unwrap();
            std::fs::write(
                &definition,
                format!(
                    "namespace legacy {{ template<class U> {placeholder} f(U x) {{ return 1; }} }}"
                ),
            )
            .unwrap();
            let first = parse(
                &before,
                "#include \"concepts.hpp\"\n#include \"declaration.hpp\"\n#include \"definition.hpp\"\n",
                compat,
                key,
            );
            let second = parse(
                &after,
                "#include \"concepts.hpp\"\n#include \"definition.hpp\"\n#include \"declaration.hpp\"\n\
                 auto bound = legacy::f(0);\n",
                compat,
                key,
            );
            assert_eq!(first, second, "{placeholder}");
            let declaration_only = parse(
                &before,
                "#include \"concepts.hpp\"\n#include \"declaration.hpp\"\n",
                compat,
                key,
            );
            assert_eq!(first, declaration_only, "{placeholder}");
            assert!(!keys.contains(&first), "{placeholder}");
            keys.push(first);
        }
        let leading = parse(&before, &pattern("int", "T"), compat, key);
        let trailing =
            parse(&after, "namespace legacy { template<class W> auto f(W) -> int; }", compat, key);
        assert_eq!(leading, trailing);
        assert!(!keys.contains(&trailing));

        let named = |which| {
            format!(
                "namespace legacy {{ template<class T> auto f(T x, T y) -> decltype({which}); }}"
            )
        };
        let first = parse(&before, &named("x"), compat, key);
        let renamed =
            parse(&after, &named("x").replace(" x,", " a,").replace("(x)", "(a)"), compat, key);
        assert_eq!(first, renamed);
        assert_ne!(first, parse(&before, &named("y"), compat, key));
    }
}

#[test]
fn non_type_template_parameter_heads_keep_placeholder_identity() {
    let dir = scratch("identity-nttp-placeholders");
    let original = dir.join("original.cpp");
    let redeclared = dir.join("redeclared.cpp");
    let concepts = "template<class T> concept C = true; template<class T> concept D = true;";
    let reversed = "template<class T> concept D = true; template<class T> concept C = true;";
    let heads = [
        // [temp.param] ignores top-level cv-qualification of the parameter type.
        ("auto", "const auto", "int h();", "h"),
        ("decltype(auto)", "decltype(auto)", "int h();", "h"),
        ("C auto", "C auto", "int h();", "h"),
        ("D auto", "D auto", "int h();", "h"),
        ("auto...", "auto...", "int h();", "h"),
        ("int", "int", "int h();", "h"),
        ("auto", "auto", "struct K;", "K"),
    ];
    for compat in [19, 22] {
        let mut distinct = Vec::new();
        for (head, other_head, declaration, name) in heads {
            let read = |fe: &FrontEnd<'_, '_>, count| {
                let ast = fe.ast;
                let decl = lookup(ast, lookup(ast, ast.tu, "legacy"), name);
                let key = plain(fe, decl);
                let redecls: Vec<_> = ast.redecls_of(decl).collect();
                assert_eq!(redecls.len(), count, "{head} {name}");
                for d in redecls {
                    assert_eq!(plain(fe, d), key, "{head} {name}");
                }
                key
            };
            let first = format!("template<{head} N> {declaration}");
            let renamed = format!("template<{other_head} Other> {declaration}");
            let source = format!("{concepts}\nnamespace legacy {{ {first} }}");
            let other = format!("{reversed}\nnamespace legacy {{ {renamed} }}");
            let both = format!("{reversed}\nnamespace legacy {{ {renamed} {first} }}");
            let key = parse(&original, &source, compat, |fe| read(fe, 1));
            assert_eq!(key, parse(&redeclared, &other, compat, |fe| read(fe, 1)), "{head} {name}");
            assert_eq!(key, parse(&redeclared, &both, compat, |fe| read(fe, 2)), "{head} {name}");
            assert!(!distinct.contains(&key), "{head} {name}");
            distinct.push(key);
        }
    }
}

#[test]
fn placeholder_return_candidate_survives_partial_move() {
    let dir = scratch("identity-placeholder-return-move");
    let before = dir.join("pre.cpp");
    let after = dir.join("post.cpp");
    let pre = "namespace legacy {
  template<class R> auto map_range(R&& r);
  template<class R> auto wrap(R&& c) { return legacy::map_range(c); }
}
";
    let post = "namespace acme { template<class U> auto map_range(U&& u); }
namespace legacy { template<class R> auto wrap(R&& c) { return acme::map_range(c); } }
";
    let key = |answer: DefinitionCandidates| {
        let DefinitionCandidates::Closed(candidates) = answer else { panic!("{answer:?}") };
        let [candidate] = candidates.as_slice() else { panic!("{candidates:?}") };
        assert_eq!(candidate.how, RefLookup::Qualified);
        assert_eq!(candidate.decl_key, candidate.found_key);
        candidate.decl_key.clone()
    };
    for compat in [19, 22] {
        let projected = parse(&before, pre, compat, |fe| {
            let ast = fe.ast;
            let f = lookup(ast, lookup(ast, ast.tu, "legacy"), "map_range");
            let movement = DeclIdentityMove::new(ast, fe.sm, RENAME, &[f], &[]).unwrap();
            let id = call_row(fe, pre, "map_range(c)");
            key(definition_candidates_after_move(&movement, id).unwrap())
        });
        let actual = parse(&after, post, compat, |fe| {
            let id = call_row(fe, post, "map_range(c)");
            key(definition_candidates(fe.ast, fe.sm, id, None).unwrap())
        });
        assert_eq!(projected, actual);
    }
}

// Reduced from downstream code. The definition-time set for `bound`
// includes both declarations, even though the call instantiates one.
const DOWNSTREAM_RETURNS: &str = "
namespace legacy {
  template<class T> auto map(T&& arg) { return arg; }
  template<class T> auto bound(T&& arg, int) { return arg; }
  template<class T> auto bound(T&& arg, int, int) { return arg; }
  template<bool, class> struct enable_if {};
  template<class T> struct enable_if<true, T> { using type = T; };
  template<bool B, class T> using enable_if_t = typename enable_if<B, T>::type;
  template<class T> struct trait { static constexpr bool value = true; };
  template<class T> enable_if_t<trait<T>::value, int> select(T*) { return 0; }
  template<class T> int explicit_result(T&&) { return 0; }
  template<class T> void call(T& x) {
    legacy::map(x);
    legacy::bound(x, 0);
    legacy::select(&x);
    legacy::explicit_result(x);
  }
}
int main() { int x = 42; legacy::call(x); }
";

const MOVED_RETURNS: &str = "
namespace legacy {
  template<bool, class> struct enable_if {};
  template<class T> struct enable_if<true, T> { using type = T; };
  template<bool B, class T> using enable_if_t = typename enable_if<B, T>::type;
  template<class T> struct trait { static constexpr bool value = true; };
}
namespace acme {
  template<class T> auto map(T&& arg) { return arg; }
  template<class T> auto bound(T&& arg, int) { return arg; }
  template<class T> auto bound(T&& arg, int, int) { return arg; }
  template<class T> legacy::enable_if_t<legacy::trait<T>::value, int> select(T*) { return 0; }
  template<class T> int explicit_result(T&&) { return 0; }
}
namespace legacy {
  template<class T> void call(T& x) {
    acme::map(x);
    acme::bound(x, 0);
    acme::select(&x);
    acme::explicit_result(x);
  }
}
int main() { int x = 42; legacy::call(x); }
";

#[test]
fn downstream_return_candidates_match_the_moved_parse() {
    let dir = scratch("identity-downstream-returns");
    let before = dir.join("before.cpp");
    let after = dir.join("after.cpp");
    let observe = |fe: &FrontEnd<'_, '_>, text, movement: Option<&DeclIdentityMove<'_>>| {
        let rows = ["map(x)", "bound(x, 0)", "select(&x)", "explicit_result(x)"]
            .map(|suffix| call_row(fe, text, suffix));
        let keys = rows.map(|id| {
            closed_keys(if let Some(movement) = movement {
                definition_candidates_after_move(movement, id).unwrap()
            } else {
                definition_candidates(fe.ast, fe.sm, id, None).unwrap()
            })
        });
        assert_eq!(keys.each_ref().map(Vec::len), [1, 2, 1, 1]);
        let mut results = fe.ast.written_refs.specs().filter(|(_, r)| r.entry == rows[1]);
        let (_, bound) = results.next().unwrap();
        assert!(results.next().is_none());
        let selected = bound.entity.unwrap();
        let proto = fe.ast.types.proto(fe.ast.decls.get(selected).ty().unwrap()).unwrap();
        assert_eq!(fe.ast.types.params(proto).len(), 2);
        let found = bound.found.unwrap();
        let (selected_key, found_key) = if let Some(movement) = movement {
            (movement.entity_key(selected).unwrap(), movement.declaration_key(found).unwrap())
        } else {
            (plain(fe, selected), plain(fe, found))
        };
        assert!(keys[1].contains(&found_key));
        (keys, selected_key, found_key)
    };

    for compat in [19, 22] {
        let projected = parse(&before, DOWNSTREAM_RETURNS, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let moved: Vec<_> = ["map", "bound", "select", "explicit_result"]
                .into_iter()
                .flat_map(|name| {
                    let name = DeclName::ident(ast.symbols().get(name).unwrap());
                    ast.lookup_local(legacy, name).to_vec()
                })
                .collect();
            let plain = observe(fe, DOWNSTREAM_RETURNS, None);
            let movement = DeclIdentityMove::new(ast, fe.sm, RENAME, &moved, &[]).unwrap();
            let projected = observe(fe, DOWNSTREAM_RETURNS, Some(&movement));
            assert_ne!(plain, projected);
            projected
        });
        let actual = parse(&after, MOVED_RETURNS, compat, |fe| observe(fe, MOVED_RETURNS, None));
        assert_eq!(projected, actual);
    }
}

const SFINAE_TYPES: &str = "
namespace legacy {
  struct Yes { static constexpr bool test = true; };
  struct No { static constexpr bool test = false; };
  template<class T> struct Cond {
    static constexpr bool value = T::test;
    static constexpr bool inverse = !T::test;
    template<int I> static constexpr bool indexed = I == 0 ? value : inverse;
  };
  template<class T> struct OtherCond { static constexpr bool value = !T::test; };
  template<bool, class> struct Enable {};
  template<class T> struct Enable<true, T> { using type = T; };
  template<bool B, class R> using EnableIf = typename Enable<B, R>::type;
}
";

fn sfinae_return_world(scope: &str, param: &str, declarations_first: bool) -> String {
    let signature = |condition: &str| {
        format!(
            "template<class {param}, class R = int> constexpr legacy::EnableIf<{condition}legacy::Cond<{param}>::value, R> f({param} x, {param} y)"
        )
    };
    let positive = signature("");
    let negative = signature("!");
    let body = if declarations_first {
        format!(
            "{positive};\n{negative};\n{} {{ return 31; }}\n{} {{ return 7; }}",
            negative.replace(" = int", ""),
            positive.replace(" = int", ""),
        )
    } else {
        format!("{negative} {{ return 31; }}\n{positive} {{ return 7; }}")
    };
    format!(
        "{SFINAE_TYPES}\nnamespace {scope} {{ {body} }}\n\
        template<class T> int probe(T x, T y) {{ return {scope}::f(x, y); }}\n\
        constexpr auto yes = {scope}::f(legacy::Yes{{}}, legacy::Yes{{}});\n\
        constexpr auto no = {scope}::f(legacy::No{{}}, legacy::No{{}});\n\
        static_assert(yes == 7 && no == 31);\n"
    )
}

#[test]
fn dependent_alias_return_keys_distinguish_candidates_and_selected_overloads() {
    let dir = scratch("identity-sfinae-return-move");
    let before = dir.join("pre.cpp");
    let after = dir.join("post.cpp");
    let read_bound = |answer: DefinitionCandidates| {
        let DefinitionCandidates::Resolved(candidate) = answer else { panic!("{answer:?}") };
        assert_eq!(candidate.how, RefLookup::Qualified);
        (candidate.decl_key, candidate.found_key)
    };
    for compat in [19, 22] {
        let pre = sfinae_return_world("legacy", "T", true);
        let post = sfinae_return_world("acme", "U", false);
        let expected = parse(&before, &pre, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "legacy");
            let name = DeclName::ident(ast.symbols().get("f").unwrap());
            let ids = ast.lookup_local(ns, name).to_vec();
            assert_eq!(ids.len(), 2);
            for &id in &ids {
                assert_eq!(plain(fe, id), plain(fe, ast.first(id)));
            }
            let movement = DeclIdentityMove::new(ast, fe.sm, RENAME, &ids, &[]).unwrap();
            let read = |id| definition_candidates_after_move(&movement, id).unwrap();
            let closed = closed_keys(read(call_row(fe, &pre, "f(x, y)")));
            assert_eq!(closed.len(), 2);
            let bound = ["f(legacy::Yes", "f(legacy::No"]
                .map(|suffix| read_bound(read(call_row(fe, &pre, suffix))));
            assert_ne!(bound[0].0, bound[1].0);
            assert_ne!(bound[0].1, bound[1].1);
            assert!(bound.iter().all(|(_, found)| closed.contains(found)));
            (closed, bound)
        });
        let actual = parse(&after, &post, compat, |fe| {
            let read = |id| definition_candidates(fe.ast, fe.sm, id, None).unwrap();
            let closed = closed_keys(read(call_row(fe, &post, "f(x, y)")));
            let bound = ["f(legacy::Yes", "f(legacy::No"]
                .map(|suffix| read_bound(read(call_row(fe, &post, suffix))));
            (closed, bound)
        });
        assert_eq!(expected, actual);

        // Dependent expression profiles can retain the first spelling.
        // Compare a nested-name-specifier written through an alias with
        // one written directly. Keep all semantic parts of the reference.
        let condition_key = |condition| {
            let source = format!(
                "{SFINAE_TYPES}\n\
                template<class T> using CondAlias = legacy::Cond<T>;\n\
                template<class T> legacy::EnableIf<{condition}, int> selected(T);\n"
            );
            parse(&before, &source, compat, |fe| plain(fe, lookup(fe.ast, fe.ast.tu, "selected")))
        };
        let direct = condition_key("::legacy::Cond<T>::value");
        assert_eq!(direct, condition_key("CondAlias<T>::value"));
        for different in ["legacy::Cond<T>::inverse", "legacy::OtherCond<T>::value"] {
            assert_ne!(direct, condition_key(different));
        }
        assert_ne!(
            condition_key("legacy::Cond<T>::template indexed<0>"),
            condition_key("legacy::Cond<T>::template indexed<1>"),
        );
    }
}

/// WP-5357, [temp.over.link] and [expr.prim.fold]. A supported fold
/// participates in a projected return type. An unknown operand still
/// makes the entire signature unavailable.
#[test]
fn dependent_return_pack_noexcept_and_fold_have_projected_keys() {
    let dir = scratch("identity-dependent-return-expressions");
    let path = dir.join("test.cpp");
    let source = "
namespace legacy {
  template<bool> struct Result { using type = int; };
  template<class... T> typename Result<(sizeof...(T) != 0)>::type count(T...);
  template<class T> typename Result<noexcept(T())>::type safe(T);
  template<bool... B> typename Result<(B && ...)>::type all();
  static constexpr bool local() { return true; }
  template<bool... B> typename Result<((B && ...) && local())>::type unsupported();
  template<bool... B> typename Result<(static_cast<bool>(B) && ...)>::type converted();
}
";
    for compat in [19, 22] {
        let keys = |text: &str, namespace: &str, rename| {
            parse(&path, text, compat, |fe| {
                let scope = lookup(fe.ast, fe.ast.tu, namespace);
                let key = |name| {
                    let d = lookup(fe.ast, scope, name);
                    decl_identity_key(fe.ast, fe.sm, d, rename)
                };
                assert!(key("unsupported").is_none());
                ["count", "safe", "all", "converted"].map(|name| key(name).unwrap())
            })
        };
        let projected = keys(source, "legacy", Some(RENAME));
        let post = source.replace("legacy", "acme");
        assert_eq!(projected, keys(&post, "acme", None));
        assert_ne!(projected[2], keys(&post.replace("B &&", "B ||"), "acme", None)[2]);
    }
}

const TYPES: &str = "
namespace legacy {
  struct Stay {};
  struct Base { struct Tag {}; };
  template<class> struct Other {};
}
";
const HOLDERS: &str = "
template<class T> struct Holder : legacy::Base {
  struct Inner {};
  static int read(legacy::Other<legacy::Stay>, legacy::Base::Tag*, Inner*, T);
};
template<class T> struct Holder<T*> : legacy::Base { struct Inner {}; };
template<> struct Holder<legacy::Stay> : legacy::Base { struct Inner {}; };
";

fn class_uses(ast: &Ast) -> [DeclId; 3] {
    ["primary", "partial", "explicit_use"].map(|name| {
        let use_decl = lookup(ast, ast.tu, name);
        ast.types.as_record(ast.decls.get(use_decl).ty().unwrap()).unwrap()
    })
}

fn holder_world(scope: &str) -> String {
    format!(
        "{TYPES}\nnamespace {scope} {{ {HOLDERS} }}\n
{scope}::Holder<double> primary;
{scope}::Holder<int*> partial;
{scope}::Holder<legacy::Stay> explicit_use;
"
    )
}

fn holder_declarations(ast: &Ast, scope: &str) -> [DeclId; 8] {
    let ns = lookup(ast, ast.tu, scope);
    let [primary, partial, explicit] = class_uses(ast);
    [
        lookup(ast, ns, "Holder"),
        primary,
        partial,
        explicit,
        lookup(ast, primary, "read"),
        lookup(ast, primary, "Inner"),
        lookup(ast, partial, "Inner"),
        lookup(ast, explicit, "Inner"),
    ]
}

#[test]
fn class_members_specializations_and_retained_types_have_independent_placement() {
    let dir = scratch("identity-split-class");
    let path = dir.join("test.cpp");
    for compat in [19, 22] {
        let before = holder_world("legacy");
        let after = holder_world("acme");
        let moved = parse(&path, &before, compat, |fe| {
            let ast = fe.ast;
            let ids = holder_declarations(ast, "legacy");
            let [holder, _, partial, explicit, _, _, partial_inner, explicit_inner] = ids;
            let ns = lookup(ast, ast.tu, "legacy");
            let base = lookup(ast, ns, "Base");
            let args = lookup(ast, ns, "Other");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[holder], &[]).unwrap();
            let keep_partial = ast.spec_info(partial).unwrap().1.from;
            assert!(ast.partial_spec_info(keep_partial).is_some());
            let retained =
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[holder], &[keep_partial, explicit])
                    .unwrap();
            for id in [base, lookup(ast, base, "Tag"), args] {
                assert_eq!(plan.entity_key(id).unwrap(), plain(fe, id));
            }
            for id in [keep_partial, partial, explicit, partial_inner, explicit_inner] {
                assert_eq!(retained.entity_key(id).unwrap(), plain(fe, id));
                assert_ne!(plan.entity_key(id).unwrap(), plain(fe, id));
            }
            assert_eq!(retained.entity_key(holder), plan.entity_key(holder));
            ids.map(|id| plan.entity_key(id).unwrap())
        });
        assert_eq!(
            moved,
            parse(&path, &after, compat, |fe| {
                holder_declarations(fe.ast, "acme").map(|id| plain(fe, id))
            })
        );
    }
}

#[test]
fn namespace_selection_matches_prefix_rewrite_with_inline_and_route_keys() {
    let dir = scratch("identity-split-prefix");
    let path = dir.join("test.cpp");
    let text = "
namespace legacy {
  inline namespace version {
    struct Type {};
    template<class T> int f(T*, Type);
  }
}
namespace keep {
  using legacy::version::f;
  using Alias = legacy::Type;
  template<class> using AliasTemplate = legacy::Type;
}
namespace Alias = legacy;
";
    for compat in [19, 22] {
        let keys = |fe: &FrontEnd<'_, '_>, root, selective| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, root);
            let version = lookup(ast, ns, "version");
            let keep = lookup(ast, ast.tu, "keep");
            let ty = lookup(ast, version, "Type");
            let shadow = lookup(ast, keep, "f");
            let alias = lookup(ast, keep, "Alias");
            let namespace_alias = lookup(ast, ast.tu, "Alias");
            let ids = [ns, version, ty, lookup(ast, version, "f"), shadow, alias, namespace_alias];
            if selective {
                let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[ns], &[]).unwrap();
                assert_eq!(plan.entity_key(shadow), plan.entity_key(ast.strip_shadow(shadow)));
                assert_eq!(
                    plan.entity_key(ast.shadow_using(shadow).unwrap()),
                    plan.entity_key(shadow)
                );
                assert_eq!(plan.entity_key(alias), plan.entity_key(ty));
                assert_eq!(
                    plan.entity_key(lookup(ast, keep, "AliasTemplate")),
                    plan.entity_key(ty)
                );
                assert_eq!(plan.entity_key(namespace_alias), plan.entity_key(ns));
                assert_ne!(plan.entity_key(shadow), plan.declaration_key(shadow));
                ids.map(|id| {
                    let key = plan.declaration_key(id).unwrap();
                    assert_eq!(key, decl_identity_key(ast, fe.sm, id, Some(RENAME)).unwrap());
                    key
                })
            } else {
                ids.map(|id| plain(fe, id))
            }
        };
        let projected = parse(&path, text, compat, |fe| keys(fe, "legacy", true));
        let rewritten = text.replace("legacy", "acme");
        assert_eq!(projected, parse(&path, &rewritten, compat, |fe| keys(fe, "acme", false)));
    }
}

#[test]
fn namespace_selection_refuses_when_placement_exhausts_its_depth_limit() {
    let dir = scratch("identity-split-depth");
    let path = dir.join("test.cpp");
    let names: Vec<_> = (0..46).map(|i| format!("n{i}")).collect();
    let mut source = String::from("namespace legacy {\n");
    for name in &names {
        writeln!(source, "namespace {name} {{").unwrap();
    }
    source.push_str("struct C { struct D {}; };\n");
    source.push_str(&"}\n".repeat(names.len() + 1));
    let with_friend = source.replace("struct D {}", "struct D { friend void f(D) {} }");
    let parameter = format!("::legacy::{}::C::D*", names.join("::"));
    let with_overload = format!(
        "{source}\nnamespace legacy {{ void f({parameter}); }}\n\
         namespace acme {{ void f({parameter}); }}\n"
    );

    for compat in [19, 22] {
        parse(&path, &source, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let innermost = names.iter().fold(legacy, |scope, name| lookup(ast, scope, name));
            let c = lookup(ast, innermost, "C");
            let d = lookup(ast, c, "D");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[legacy], &[]).unwrap();

            let renamed_c = decl_identity_key(ast, fe.sm, c, Some(RENAME)).unwrap();
            assert_eq!(plan.declaration_key(c).unwrap(), renamed_c);
            assert_ne!(decl_identity_key(ast, fe.sm, d, Some(RENAME)).unwrap(), plain(fe, d));
            assert_eq!(plan.declaration_key(d), Err(DeclIdentityMoveError::Unkeyable(d)));
        });

        parse(&path, &with_friend, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let name = DeclName::ident(ast.symbols().get("f").unwrap());
            let f = ast
                .decls
                .ids()
                .find(|&d| ast.decls.function(d).is_some() && ast.decls.get(d).name() == name)
                .unwrap();
            let refusal = DeclIdentityMove::new(ast, fe.sm, RENAME, &[legacy], &[]).unwrap_err();
            assert_eq!(refusal, DeclIdentityMoveError::Unkeyable(ast.entity_key(f)));
        });

        parse(&path, &with_overload, compat, |fe| {
            let ast = fe.ast;
            let legacy = lookup(ast, ast.tu, "legacy");
            let innermost = names.iter().fold(legacy, |scope, name| lookup(ast, scope, name));
            let d = lookup(ast, lookup(ast, innermost, "C"), "D");
            let moved = lookup(ast, legacy, "f");
            let refusal = DeclIdentityMove::new(ast, fe.sm, RENAME, &[moved], &[]).unwrap_err();
            assert_eq!(refusal, DeclIdentityMoveError::Unkeyable(d));
        });
    }
}

const FRIENDS: &str = "
struct Box { friend int get(Box, legacy::Stay) { return 7; } };
int get(Box, legacy::Stay);
template<class T> struct Wrap {
  friend int inner(Wrap, legacy::Stay) { return 7; }
};
";

#[test]
fn friends_defined_in_moved_classes_follow_their_entity_anchors() {
    let dir = scratch("identity-split-friends");
    let path = dir.join("test.cpp");
    for compat in [19, 22] {
        let read = |fe: &FrontEnd<'_, '_>, root, moved: bool| {
            let ast = fe.ast;
            let scope = lookup(ast, ast.tu, root);
            let box_decl = lookup(ast, scope, "Box");
            let wrap = lookup(ast, scope, "Wrap");
            let get = lookup(ast, scope, "get");
            let inner = ast.symbols().get("inner").unwrap();
            let ids = ast.decls.ids().filter(|&d| {
                ast.decls.function(d).is_some() && ast.decls.get(d).name().as_ident() == Some(inner)
            });
            assert_ne!(ast.first(get), get);
            let plan = moved.then(|| {
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[box_decl, wrap], &[]).unwrap()
            });
            if let Some(plan) = &plan {
                assert_eq!(plan.entity_key(get), plan.entity_key(ast.first(get)));
            }
            let mut keys: Vec<_> = ids
                .chain([get])
                .map(|id| {
                    plan.as_ref().map_or_else(|| plain(fe, id), |m| m.entity_key(id).unwrap())
                })
                .collect();
            keys.sort_unstable();
            keys.dedup();
            assert_eq!(keys.len(), 3);
            keys
        };
        let source = |scope| {
            format!(
                "{TYPES}\nnamespace {scope} {{ {FRIENDS} }}\n{scope}::Wrap<int> use_wrap;\n
int call() {{ return inner(use_wrap, legacy::Stay{{}}); }}"
            )
        };
        let keys = parse(&path, &source("legacy"), compat, |fe| read(fe, "legacy", true));
        assert_eq!(keys, parse(&path, &source("acme"), compat, |fe| read(fe, "acme", false)));
    }
}

#[test]
fn a_selected_specialization_cannot_leave_its_primary_behind() {
    let dir = scratch("identity-split-specialization");
    let path = dir.join("test.cpp");
    let text = "
namespace legacy { template<class T> struct C {}; template<> struct C<int> {}; }
namespace acme { template<class T> struct C {}; template<> struct C<int> {}; }
legacy::C<int> instance;
";
    for compat in [19, 22] {
        parse(&path, text, compat, |fe| {
            let ast = fe.ast;
            let id = lookup(ast, ast.tu, "instance");
            let spec = ast.types.as_record(ast.decls.get(id).ty().unwrap()).unwrap();
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[spec], &[]).err(),
                Some(DeclIdentityMoveError::SpecializationWithoutTemplate(ast.first(spec))),
            );
        });
    }
}

#[test]
fn selecting_a_specialization_refuses_when_its_template_placement_is_too_deep() {
    let dir = scratch("identity-split-specialization-depth");
    let path = dir.join("test.cpp");
    let names: Vec<_> = (0..46).map(|i| format!("n{i}")).collect();
    let mut source = String::from("namespace legacy {\n");
    for name in &names {
        writeln!(source, "namespace {name} {{").unwrap();
    }
    source.push_str("template<class T> struct D {};\ntemplate<> struct D<int> {};\n");
    source.push_str(&"}\n".repeat(names.len() + 1));
    writeln!(source, "::legacy::{}::D<int> inst;", names.join("::")).unwrap();

    for compat in [19, 22] {
        parse(&path, &source, compat, |fe| {
            let ast = fe.ast;
            let inst = lookup(ast, ast.tu, "inst");
            let spec = ast.types.as_record(ast.decls.get(inst).ty().unwrap()).unwrap();
            let (_, info) = ast.spec_info(spec).unwrap();
            assert_eq!(info.kind, SpecKind::ExplicitSpecialization);
            // The primary's placement walk takes 49 steps, beyond MAX_DEPTH.
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[spec], &[]).err(),
                Some(DeclIdentityMoveError::Unkeyable(ast.first(spec))),
            );
            DeclIdentityMove::new(ast, fe.sm, RENAME, &[info.template, spec], &[]).unwrap();
        });
    }
}

#[test]
fn destination_correspondence_compares_both_projected_signatures() {
    let dir = scratch("identity-split-signature-collisions");
    let path = dir.join("test.cpp");
    let noexcept = "
namespace legacy { int f(int) noexcept { return 7; } }
namespace acme { int f(int) { return 13; } }
";
    let types = "
namespace legacy { struct Shared {}; int f(Shared) { return 7; } }
namespace acme { int f(legacy::Shared) { return 13; } }
";
    for compat in [19, 22] {
        for (text, move_type) in [(noexcept, false), (types, true)] {
            parse(&path, text, compat, |fe| {
                let ast = fe.ast;
                let legacy = lookup(ast, ast.tu, "legacy");
                let incoming = lookup(ast, legacy, "f");
                let existing = lookup(ast, lookup(ast, ast.tu, "acme"), "f");
                let mut ids = vec![incoming];
                if move_type {
                    ids.push(lookup(ast, legacy, "Shared"));
                }
                assert_eq!(
                    DeclIdentityMove::new(ast, fe.sm, RENAME, &ids, &[]).err(),
                    Some(DeclIdentityMoveError::DestinationCollision {
                        incoming,
                        existing,
                        kind: Clash
                    }),
                );
            });
        }
    }
}

#[test]
fn module_invisible_destination_declarations_still_occupy_their_identities() {
    let dir = scratch("identity-split-module-collision");
    // The hidden functions are attached to the global module through
    // the linkage specification, even though their declarations are
    // visible only inside the named module.
    std::fs::write(
        dir.join("m.cppm"),
        r#"
export module hidden_entity;
extern "C++" {
  namespace acme {
    constexpr int conflict(int) { return 13; }
    constexpr int distinct(long) { return 29; }
  }
}
export inline int from_import() { return acme::conflict(0) + acme::distinct(0); }
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("use.cpp"),
        "import hidden_entity;\n\
         namespace legacy { int conflict(int); int distinct(int); }\n\
         int use() { return legacy::conflict(0) + from_import(); }\n",
    )
    .unwrap();
    for compat in [19, 22] {
        let compat_flag = format!("-fclang-compat={compat}");
        let bmi = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(["--driver-mode=g++", "-std=c++20", &compat_flag])
            .args(["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"])
            .current_dir(&dir)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&bmi.stderr);
        assert!(bmi.status.success(), "{stderr}");
        assert!(stderr.contains("with a declaration image of "), "{stderr}");

        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(dir.clone());
        opts.pp_record = true;
        let args = [
            "-std=c++20".to_owned(),
            compat_flag,
            "-fkiln-bmi-image".to_owned(),
            "-fmodule-file=hidden_entity=m.pcm".to_owned(),
            "-fsyntax-only".to_owned(),
            "use.cpp".to_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |fe| {
            assert!(!fe.pp.record().unwrap().images().is_empty());
            let ast = fe.ast;
            let source = lookup(ast, ast.tu, "legacy");
            let destination = lookup(ast, ast.tu, "acme");
            let incoming = lookup(ast, source, "conflict");
            let existing = lookup(ast, destination, "conflict");
            assert_ne!(ast.modules.owner(existing).unit, 0);
            assert!(matches!(
                ast.lookup_ns_qualified_name(destination, "conflict", LookupKind::All),
                NsLookupResult::NotFound
            ));
            assert_eq!(
                decl_identity_key(ast, fe.sm, incoming, Some(RENAME)).unwrap(),
                plain(fe, existing)
            );
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[incoming], &[]).unwrap_err(),
                DeclIdentityMoveError::DestinationCollision { incoming, existing, kind: Clash }
            );

            let incoming = lookup(ast, source, "distinct");
            let existing = lookup(ast, destination, "distinct");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[incoming], &[]).unwrap();
            assert_ne!(plan.declaration_key(incoming).unwrap(), plain(fe, existing));
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        assert!(report.value.is_some());
    }
}

#[test]
fn destination_overloads_and_ambiguities_are_checked_with_remapped_types() {
    let dir = scratch("identity-split-collisions");
    let path = dir.join("test.cpp");
    let before = "
namespace legacy { struct Stay {}; int f(Stay) { return 7; } }
namespace acme { struct Stay {}; int f(Stay) { return 13; } }
";
    let after = "
namespace legacy { struct Stay {}; }
namespace acme {
  struct Stay {}; int f(Stay) { return 13; }
  int f(legacy::Stay) { return 7; }
}
";
    for compat in [19, 22] {
        let (moved, stays) = parse(&path, before, compat, |fe| {
            let ast = fe.ast;
            let f = |ns| lookup(ast, lookup(ast, ast.tu, ns), "f");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[f("legacy")], &[]).unwrap();
            let moved = plan.entity_key(f("legacy")).unwrap();
            let stays = plan.entity_key(f("acme")).unwrap();
            assert_ne!(moved, stays);
            assert_eq!(stays, plain(fe, f("acme")));
            (moved, stays)
        });
        parse(&path, after, compat, |fe| {
            let ast = fe.ast;
            let ns = lookup(ast, ast.tu, "acme");
            let f = ast.symbols().get("f").unwrap();
            let keys: Vec<_> =
                ast.lookup_local(ns, DeclName::ident(f)).iter().map(|d| plain(fe, d)).collect();
            assert_eq!(keys.len(), 2);
            assert!(keys.contains(&moved) && keys.contains(&stays));
        });
        let clash = before.replace("f(Stay) { return 13; }", "f(legacy::Stay) { return 13; }");
        parse(&path, &clash, compat, |fe| {
            let ast = fe.ast;
            let f = |ns| lookup(ast, lookup(ast, ast.tu, ns), "f");
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, RENAME, &[f("legacy")], &[]).err(),
                Some(DeclIdentityMoveError::DestinationCollision {
                    incoming: ast.first(f("legacy")),
                    existing: ast.first(f("acme")),
                    kind: Clash,
                })
            );
        });
        let ambiguous = format!(
            "{before}\nnamespace target {{
inline namespace x {{ namespace dest {{}} }}
inline namespace y {{ namespace dest {{}} }}
}}"
        );
        parse(&path, &ambiguous, compat, |fe| {
            let ast = fe.ast;
            let d = lookup(ast, lookup(ast, ast.tu, "legacy"), "f");
            let rename = NamespaceRename { from: RENAME.from, to: &["target", "dest"] };
            assert_eq!(
                DeclIdentityMove::new(ast, fe.sm, rename, &[d], &[]).err(),
                Some(DeclIdentityMoveError::DestinationAmbiguous {
                    incoming: d,
                    scope: lookup(ast, ast.tu, "target"),
                    existing: lookup(ast, lookup(ast, lookup(ast, ast.tu, "target"), "x"), "dest"),
                })
            );
        });
    }
}

#[path = "decl_identity_move/written.rs"]
mod written;

#[path = "decl_identity_move/qualified.rs"]
mod qualified;

#[path = "decl_identity_move/qualified_closure.rs"]
mod qualified_closure;

#[path = "decl_identity_move/block_externs.rs"]
mod block_externs;

#[path = "decl_identity_move/specialization_owners.rs"]
mod specialization_owners;

#[path = "decl_identity_move/stays.rs"]
mod stays;

// [temp.friend] The implicit primary introduced by FT<int> owns no written
// body. Its definition comes from the friend template in the class pattern.
#[test]
fn instantiated_friend_template_follows_its_defining_class() {
    let dir = scratch("identity-instantiated-friend");
    let path = dir.join("test.cpp");
    let source = "
namespace legacy {
  template<class T> struct FT {
    template<class U> friend constexpr int fget(FT const&, U) { return 1; }
  };
}
static_assert(fget(legacy::FT<int>{}, 1) == 1);
";
    // A visible namespace redeclaration may anchor the entity before
    // instantiating FT<int> creates the friend primary.
    let visible =
        source.replace("  };", "  }; template<class U> constexpr int fget(FT<int> const&, U);");
    for source in [source, &visible] {
        for compat in [19, 22] {
            let expected = parse(&path, &source.replace("legacy", "acme"), compat, |fe| {
                plain(fe, friend_call(fe.ast))
            });
            parse(&path, source, compat, |fe| {
                let ast = fe.ast;
                let call = friend_call(ast);
                let primary = ast.spec_info(call).unwrap().1.template;
                let instantiated =
                    ast.redecls_of(primary).find(|&d| ast.instantiated_from(d).is_some()).unwrap();
                let written = ast.instantiated_from(instantiated).unwrap();
                let record = ast.decls.lexical_ctx(instantiated).unwrap();
                let class = lookup(ast, lookup(ast, ast.tu, "legacy"), "FT");
                assert_eq!(ast.spec_info(record).unwrap().1.template, class);
                assert_ne!(plain(fe, call), expected);
                for moved in [&[class, written][..], &[class][..]] {
                    let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, moved, &[]).unwrap();
                    assert_eq!(plan.declaration_key(call).unwrap(), expected);
                }
                let owners = DeclIdentityMove::owners_of(ast, ast.first(primary)).unwrap();
                assert!(owners.contains(&record) && owners.contains(&written), "{owners:?}");
            });
        }
    }
}

fn friend_call(ast: &Ast) -> DeclId {
    let name = DeclName::ident(ast.symbols().get("fget").unwrap());
    let mut calls =
        ast.decls.ids().filter(|&d| ast.decls.get(d).name() == name && ast.spec_info(d).is_some());
    let call = calls.next().unwrap();
    assert!(calls.next().is_none());
    call
}

// [temp.friend] A declaration inside FT does not move a definition written
// separately in the enclosing namespace. Only its signature type moves.
#[test]
fn instantiated_friend_template_declared_only_keeps_its_namespace() {
    let dir = scratch("identity-declared-friend");
    let path = dir.join("test.cpp");
    let class = "
template<class T> struct FT {
  template<class U> friend constexpr int fget(FT const&, U);
};
static_assert(sizeof(FT<int>) > 0);
";
    let source = format!(
        "namespace legacy {{ {class}
template<class U> constexpr int fget(FT<int> const&, U) {{ return 1; }}
}}
static_assert(fget(legacy::FT<int>{{}}, 1) == 1);
"
    );
    let after = format!(
        "namespace acme {{ {class} }}
namespace legacy {{
template<class U> constexpr int fget(acme::FT<int> const&, U) {{ return 1; }}
}}
static_assert(legacy::fget(acme::FT<int>{{}}, 1) == 1);
"
    );
    for compat in [19, 22] {
        let expected = parse(&path, &after, compat, |fe| plain(fe, friend_call(fe.ast)));
        parse(&path, &source, compat, |fe| {
            let ast = fe.ast;
            let call = friend_call(ast);
            let primary = ast.spec_info(call).unwrap().1.template;
            let instantiated =
                ast.redecls_of(primary).find(|&d| ast.instantiated_from(d).is_some()).unwrap();
            let record = ast.decls.lexical_ctx(instantiated).unwrap();
            let owners = DeclIdentityMove::owners_of(ast, instantiated).unwrap();
            assert!(!owners.contains(&record), "{owners:?}");
            let ft = lookup(ast, lookup(ast, ast.tu, "legacy"), "FT");
            let plan = DeclIdentityMove::new(ast, fe.sm, RENAME, &[ft], &[]).unwrap();
            assert_ne!(plain(fe, call), expected);
            assert_eq!(plan.declaration_key(call).unwrap(), expected);
        });
    }
}

#[path = "decl_identity_move/merge.rs"]
mod merge;

#[path = "decl_identity_move/grid.rs"]
mod grid;

#[path = "decl_identity_move/repeated_usings.rs"]
mod repeated_usings;

#[path = "decl_identity_move/claim.rs"]
mod claim;

#[path = "decl_identity_move/friend_grid.rs"]
mod friend_grid;

#[path = "decl_identity_move/unnamed_grid.rs"]
mod unnamed_grid;

#[path = "decl_identity_move/retained.rs"]
mod retained;
