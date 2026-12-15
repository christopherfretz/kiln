//! WP-5342, spec/abi.md "Template specializations" and "Symbol dependencies".
//! Specialization identities and emission use the finished unit.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use kiln_driver::linkage_names::{Elsewhere, Emission, NoSymbol};
use kiln_driver::{
    AttributionUnknown, DependencyMatches, LinkageVariant, attributed_linkage_names,
};

use super::{compare, first, key, meets, parse, row};

/// [temp.deduct]/8 and [temp.inst]/5. Failed deduction, unevaluated use,
/// deferred emission and explicit instantiation ([temp.explicit]).
#[test]
fn discarded_candidates_and_late_instantiations() {
    parse(
        r"
struct Item {};
template<class T> T&& probe();
using Ref = decltype(probe<Item>());
template<class T> typename T::missing discard(T);
long discard(...);
auto x = discard(Item{});
auto again = discard(Item{});
template<class T> typename T::missing blocked(T) = delete;
long blocked(...);
auto y = blocked(Item{});
template<class T> int deferred(T);
int use(Item i) { return deferred(i); }
template<class T> int deferred(T) { return 1; }
template<class T> int outside(T);
int imported(Item i) { return outside(i); }
template<class T> int supplied(T x) { return sizeof(x); }
extern template int supplied<Item>(Item);
template<class T> int forced(T x) { return sizeof(x); }
template int forced<Item>(Item);
template<class T> struct Polymorphic { virtual int get(); };
template<class T> int Polymorphic<T>::get() { return 8; }
Polymorphic<Item> object;
",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            let item = key(&tu, "Item");
            for (name, why) in [
                ("probe", NoSymbol::DeclarationOnly),
                ("discard", NoSymbol::FailedSubstitution),
                ("blocked", NoSymbol::FailedSubstitution),
            ] {
                let candidate = tu
                    .entities
                    .iter()
                    .find(|e| {
                        e.qualified_name.as_ref() == name && fe.ast.spec_info(e.decl).is_some()
                    })
                    .unwrap_or_else(|| panic!("no specialization for {name}"));
                assert!(candidate.key.is_some(), "{candidate:?}");
                assert_eq!(tu.entities.iter().filter(|e| e.key == candidate.key).count(), 1);
                assert_eq!(candidate.emission, Emission::NoSymbol(why));
                assert!(candidate.symbols.as_ref().unwrap().is_empty());
                assert!(candidate.definition.is_none() && !candidate.defined_here);
            }
            for name in ["deferred", "outside", "supplied", "forced", "Polymorphic<Item>::get"] {
                let function = row(&tu, name);
                assert!(function.key.is_some());
                assert!(meets(first(&tu, name), item), "{function:?}");
            }
            assert_eq!(row(&tu, "outside").emission, Emission::Elsewhere(Elsewhere::NoDefinition));
            assert!(matches!(row(&tu, "forced").emission, Emission::Always(_)));
            assert!(row(&tu, "deferred").defined_here);
            compare(&tu, &[item]);
        },
    );
}

/// [temp.deduct]/8, [temp.inst] and spec/abi.md "Template specializations".
/// A second deduction after class completion can succeed without joining
/// the failed attempt's redeclaration chain. The usable group must win.
#[test]
fn failed_then_formed_has_one_specialization_group_per_key() {
    let source = "template<class T> auto ip(T* p) -> decltype(p->x);
long ip(...);
struct Inc;
long r1 = ip((Inc*)0);
struct Inc { int x; };
int r2() { return ip((Inc*)0); }
";
    let collect = |src: &str, defined: bool| {
        let images = Mutex::new(Vec::new());
        parse(src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let eager = kiln_driver::linkage_names(fe, None);
            let mut specialization = tu.entities.iter().filter(|e| {
                e.qualified_name.as_ref() == "ip" && fe.ast.spec_info(e.decl).is_some()
            });
            let group = specialization.next().unwrap();
            assert!(specialization.next().is_none(), "duplicate ip groups: {tu:?}");
            let identity = group.key.as_deref().unwrap();
            let other = eager
                .entities
                .iter()
                .filter(|e| e.key.as_deref() == Some(identity))
                .collect::<Vec<_>>();
            assert_eq!(other.len(), 1);
            let [symbol] = group.symbols.as_deref().unwrap() else { panic!("{group:?}") };
            assert_eq!(&*symbol.name, "_Z2ipI3IncEDtptfp_1xEPT_");
            assert_eq!(symbol.emission, group.emission);
            assert_eq!(group.defined_here, defined);
            if defined {
                assert!(group.provider.is_some());
                assert!(matches!(group.emission, Emission::OnUse(_)), "{group:?}");
            } else {
                assert!(group.provider.is_none());
                assert_eq!(group.emission, Emission::Elsewhere(Elsewhere::NoDefinition));
            }
            assert_eq!(other[0].decl, group.decl);
            assert_eq!(other[0].emission, group.emission);
            assert_eq!(other[0].symbols.as_ref().unwrap()[0].name, symbol.name);
            let inc = key(&tu, "Inc");
            compare(&tu, &[identity]);
            compare(&tu, &[inc]);
            compare(&tu, &[identity, inc]);
            images.lock().unwrap().push(identity.to_vec());
        });
        images.into_inner().unwrap()
    };
    // Preserve the same opaque identity if the failed attempt is absent
    // or the TU also provides a definition of the specialization.
    let expected = collect(source, false);
    let complete = source.replace(
        "long r1 = ip((Inc*)0);\nstruct Inc { int x; };",
        "struct Inc { int x; };\nlong r1 = ip((Inc*)0);",
    );
    assert_eq!(collect(&complete, false), expected);
    let provider = source.replace("decltype(p->x);", "decltype(p->x) { return p->x; }");
    assert_eq!(collect(&provider, true), expected);
}

/// [temp.spec], [temp.inst], [temp.spec.partial] and [class.ctor].
#[test]
fn class_member_constructor_and_variable_template_arguments() {
    let source = r"
namespace old { struct Item { using type = int; }; struct Other { using type = int; }; }
template<class T> struct Host {
    template<class U> Host(U, typename U::type = 0) {}
    T value() { return {}; }
};
template<class T> inline int counter = sizeof(T);
template<class T> inline int counter<T*> = 2;
template<> inline int counter<old::Other> = 3;
template<class T> int body(T v) {
    Host<T> obj(v);
    T sink = obj.value();
    return counter<T> + counter<T*> + counter<old::Other> + sizeof(sink);
}
using Alias = old::Item;
int result() { return body(Alias{}); }
int *get() { return &counter<old::Item>; }
";
    let collect = |src: &str| {
        let images = Mutex::new(Vec::new());
        parse(src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let item = key(&tu, "old::Item");
            let other = key(&tu, "old::Other");
            let mut names = BTreeMap::new();
            let mut counters = BTreeSet::new();
            let mut ctors = Vec::new();
            for e in &tu.entities {
                let name = e.qualified_name.as_ref();
                let counter = name.starts_with("counter");
                if !counter && !name.starts_with("Host<") && name != "body" {
                    continue;
                }
                let symbols = e.symbols.as_ref().unwrap();
                for s in symbols {
                    if counter {
                        assert!(counters.insert(e.key.as_deref().unwrap()));
                        assert_ne!(meets(s, item), meets(s, other));
                    } else {
                        assert!(meets(s, item), "{s:?}");
                        assert!(!meets(s, other), "body-only reference leaked");
                    }
                    if matches!(s.variant, LinkageVariant::C1 | LinkageVariant::C2)
                        && fe.ast.spec_info(e.decl).is_some()
                    {
                        ctors.push(s.variant);
                    }
                    let identity = e.key.clone().unwrap();
                    assert!(names.insert(s.name.clone(), identity).is_none());
                }
            }
            assert_eq!(counters.len(), 3);
            assert_eq!(ctors.len(), 2, "{names:?}");
            assert!(ctors.contains(&LinkageVariant::C1) && ctors.contains(&LinkageVariant::C2));
            assert!(names.keys().any(|n| n.contains("5value")));
            compare(&tu, &[item, other]);
            images.lock().unwrap().push(names);
        });
        images.into_inner().unwrap()
    };
    let edited = format!("int padding;\n{}", source.replace("body(Alias{})", "body(old::Item{})"));
    assert_eq!(collect(source), collect(&edited));
}

/// [basic.lookup.argdep] and [temp.dep.candidate].
#[test]
fn unresolved_free_lookup_in_a_bound_signature_remains_partial() {
    parse(
        r"
struct Item {};
template<class T> int select(T);
template<class T> auto pick(T t) -> decltype(select(t)) { return select(t); }
template<class T> auto fixed(T t) -> decltype(::select(t)) { return ::select(t); }
int use(Item i) { return pick(i) + fixed(i); }
",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            let item = key(&tu, "Item");
            let ast = fe.ast;
            let select = ast
                .lookup_local(
                    ast.tu,
                    kiln_ast::names::DeclName::ident(ast.symbols().get("select").unwrap()),
                )
                .single()
                .unwrap();
            let template = kiln_driver::decl_identity_key(ast, fe.sm, select, None).unwrap();
            assert!(meets(first(&tu, "fixed"), &template));
            let DependencyMatches::Partial { undetermined, .. } = tu.symbols_depending_on(&[item])
            else {
                panic!("free lookup was treated as a bound member");
            };
            assert!(
                undetermined.iter().any(|u| {
                    tu.entities[u.entity].qualified_name.as_ref() == "pick"
                        && u.cause == AttributionUnknown::Unresolved
                }),
                "{undetermined:?}"
            );
            compare(&tu, &[item]);
        },
    );
}

/// [expr.prim.lambda.closure] and Itanium C++ ABI §5.1.8.
#[test]
fn numbered_closures_distinguish_signature_and_ordinal_across_unrelated_edits() {
    let source = r"
template<class T> int invoke(T f) { return f(0); }
inline int test() {
  return invoke([](int n){ return n; }) + invoke([](int n){ return n+1; })
    + invoke([](unsigned n){ return n+2; });
}
int use() { return test(); }
template<class T> int k(T) { return 0; }
inline int body() {
  return k([](auto x){ return 1; }) + k([]<class T>(T x){ return 2; })
       + k([](auto... x){ return 3; }) + k([]<class... T>(T... x){ return 4; })
       + k([](auto, auto){ return 5; }) + k([]<class T>(T, auto){ return 6; })
       + k([]<class T, class U>(T, U){ return 7; });
}
int use_generic() { return body(); }
";
    // [expr.prim.lambda.closure], [dcl.fct] and Itanium ABI §5.1.8.
    // The lambda signature encodes written template parameters only.
    // Invented and written parameters can have identical canonical types
    // and the same ordinal, even with packs or a mixed template head.
    let expected = [
        "_Z1kIZ4bodyvEUlDpT_E_EiT_",
        "_Z1kIZ4bodyvEUlT_E_EiS0_",
        "_Z1kIZ4bodyvEUlT_T0_E_EiS0_",
        "_Z1kIZ4bodyvEUlTpTyDpT_E_EiT_",
        "_Z1kIZ4bodyvEUlTyT_E_EiS0_",
        "_Z1kIZ4bodyvEUlTyT_T0_E_EiS0_",
        "_Z1kIZ4bodyvEUlTyTyT_T0_E_EiS0_",
        "_Z6invokeIZ4testvEUliE0_EiT_",
        "_Z6invokeIZ4testvEUliE_EiT_",
        "_Z6invokeIZ4testvEUljE_EiT_",
    ];
    let collect = |src: &str| {
        let images = Mutex::new(Vec::new());
        parse(src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let mut names = BTreeMap::new();
            for e in &tu.entities {
                let owner = match e.qualified_name.as_ref() {
                    "invoke" => "test",
                    "k" => "body",
                    _ => continue,
                };
                let s = &e.symbols.as_ref().unwrap_or_else(|why| panic!("{why:?} {e:?}"))[0];
                assert!(meets(s, key(&tu, owner)), "{s:?}");
                let id = e.key.as_deref().unwrap();
                let (_, spec) = fe.ast.spec_info(e.decl).unwrap();
                let kiln_ast::types::ArgView::Type(q) = fe.ast.types.args(spec.args)[0].view()
                else {
                    panic!("missing closure argument");
                };
                let closure = fe.ast.types.as_record(q).unwrap();
                let arg = kiln_driver::decl_identity_key(fe.ast, fe.sm, closure, None).unwrap();
                assert!(meets(s, &arg), "{s:?}");
                compare(&tu, &[&arg]);
                assert!(names.insert(s.name.to_string(), (id.to_vec(), arg)).is_none());
            }
            assert_eq!(names.keys().map(String::as_str).collect::<Vec<_>>(), expected);
            assert_eq!(
                names.values().map(|(id, _)| id).collect::<BTreeSet<_>>().len(),
                expected.len()
            );
            assert_eq!(
                names.values().map(|(_, arg)| arg).collect::<BTreeSet<_>>().len(),
                expected.len()
            );
            images.lock().unwrap().push(names);
        });
        let images = images.into_inner().unwrap();
        assert_eq!(images[0], images[1]);
        images
    };
    let edited = format!("inline int unrelated() {{ return []{{return 1;}}(); }}\n{source}");
    assert_eq!(collect(source), collect(&edited));
}

/// [temp.param], [temp.dep] and [temp.deduct].
#[test]
fn dependent_template_head_keeps_the_unique_variable_template() {
    parse(
        r"
struct Payload {};
template<bool> struct Requires { using type = bool; };
template<class T> inline constexpr bool valid = true;
template<class T, typename Requires<valid<T>>::type = true>
int gated(T) { return 1; }
int use(Payload p) { return gated(p); }
",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            let payload = key(&tu, "Payload");
            let ast = fe.ast;
            let valid = ast
                .lookup_local(
                    ast.tu,
                    kiln_ast::names::DeclName::ident(ast.symbols().get("valid").unwrap()),
                )
                .single()
                .unwrap();
            let template = kiln_driver::decl_identity_key(ast, fe.sm, valid, None).unwrap();
            let sym = first(&tu, "gated");
            assert!(sym.name.contains("5valid"), "{sym:?}");
            assert!(meets(sym, &template));
            assert!(meets(sym, payload));
            compare(&tu, &[payload, &template]);
        },
    );
}

/// [temp.inst], [expr.prim.lambda.closure] and [stmt.dcl].
#[test]
fn nested_symbols_of_an_emitted_specialization_follow_its_argument() {
    parse(
        r"
namespace old { struct Item {}; }
int init();
template<class T> inline int wrap(T) {
    return [] { static int n = init(); return n; }();
}
int use() { return wrap(old::Item{}); }
",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            let item = key(&tu, "old::Item");
            let group = row(&tu, "wrap");
            assert!(group.key.is_some() && group.defined_here, "{group:?}");
            let symbols = group.symbols.as_ref().unwrap();
            // Clang 19/22 emit the specialization, its lambda call operator,
            // the local storage and its initialization guard.
            for expected in [
                "_Z4wrapIN3old4ItemEEiT_",
                "_ZZ4wrapIN3old4ItemEEiT_ENKUlvE_clEv",
                "_ZZZ4wrapIN3old4ItemEEiT_ENKUlvE_clEvE1n",
                "_ZGVZZ4wrapIN3old4ItemEEiT_ENKUlvE_clEvE1n",
            ] {
                let symbol = symbols
                    .iter()
                    .find(|s| s.name.as_ref() == expected)
                    .unwrap_or_else(|| panic!("missing {expected} in {group:?}"));
                assert!(matches!(symbol.emission, Emission::OnUse(_)), "{symbol:?}");
                assert!(meets(symbol, item), "{symbol:?}");
            }
            compare(&tu, &[item]);
        },
    );
}

/// [temp.explicit], [temp.dep.type] and Itanium C++ ABI §5.1.1.
#[test]
fn bound_signature_distinguishes_a_tag_trial_from_written_template_arguments() {
    let source = "namespace old { struct R {}; struct Item { using type=R; }; }
template<class T> typename T::type get(T) { return {}; }
template old::R get<old::Item>(old::Item);";
    parse(source, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let result = key(&tu, "old::R");
        let item = key(&tu, "old::Item");
        let symbol = first(&tu, "get");
        let trial = super::dependency(symbol, result);
        assert!(trial.tag_conditional, "{trial:?}");
        assert_eq!(trial.occurrences.len(), 1);
        assert_eq!(trial.occurrences[0].offset as usize, source.find("R get<").unwrap());
        assert_eq!(super::offsets(symbol, item), [144, 155]);
        compare(&tu, &[item]);
        compare(&tu, &[result]);
    });
}
