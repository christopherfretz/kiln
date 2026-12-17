//! WP-5336. The eager symbol walk is the authority for reverse queries.
#![forbid(unsafe_code)]
#[path = "linkage_attribution/anonymous_bounds.rs"]
mod anonymous_bounds;
#[path = "linkage_attribution/block_extern.rs"]
mod block_extern;
#[path = "linkage_attribution/block_host.rs"]
mod block_host;
#[path = "linkage_attribution/block_selection.rs"]
mod block_selection;
#[path = "linkage_attribution/bounds.rs"]
mod bounds;
#[path = "linkage_attribution/closure_arguments.rs"]
mod closure_arguments;
#[path = "linkage_attribution/constrained_templates.rs"]
mod constrained_templates;
#[path = "linkage_attribution/deep_and_builtin_identity.rs"]
mod deep_and_builtin_identity;
mod scratch;
#[path = "linkage_attribution/sites.rs"]
mod sites;
#[path = "linkage_attribution/specializations.rs"]
mod specializations;

use kiln_ast::names::DeclName;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    AttributionUnknown, DeclIdentityMove, DependencyMatches, LinkageEntity, LinkageSymbol,
    LinkageVariant, NamespaceRename, TuLinkage, attributed_linkage_names,
    attributed_linkage_names_after_move, decl_identity_key, linkage_names,
};

fn parse(src: &str, written: bool, check: impl Fn(&FrontEnd<'_, '_>) + Sync) {
    parse_with_standard(src, "c++20", written, check);
}

fn parse_with_standard(
    src: &str,
    standard: &str,
    written: bool,
    check: impl Fn(&FrontEnd<'_, '_>) + Sync,
) {
    let dir = scratch::scratch("abi-dependencies");
    let path = dir.join("client.cpp");
    std::fs::write(&path, src).unwrap();
    for level in [19, 22] {
        let mut opts = FrontEndOptions::default();
        opts.written_refs = written;
        if !written {
            // Verification forces recording even when this caller opted
            // out. Keep the missing-evidence control independent of CI.
            opts.environment =
                kiln_driver::env::Environment::fixed([("KILN_VERIFY_WRITTEN_REFS", "0")]);
        }
        opts.static_init_facts = true;
        let args = [
            "-fsyntax-only".into(),
            format!("-std={standard}"),
            format!("-fclang-compat={level}"),
            path.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, &check).unwrap();
        assert_eq!(report.errors, 0, "{:?}", report.first_error);
        report.value.unwrap();
    }
}

fn row<'a>(tu: &'a TuLinkage, name: &str) -> &'a LinkageEntity {
    tu.entities
        .iter()
        .find(|e| &*e.qualified_name == name)
        .unwrap_or_else(|| panic!("missing {name}"))
}
fn first<'a>(tu: &'a TuLinkage, name: &str) -> &'a LinkageSymbol {
    &row(tu, name).symbols.as_ref().unwrap()[0]
}
fn key<'a>(tu: &'a TuLinkage, name: &str) -> &'a [u8] {
    row(tu, name).key.as_deref().unwrap()
}
fn meets(sym: &LinkageSymbol, k: &[u8]) -> bool {
    sym.attribution
        .as_ref()
        .unwrap_or_else(|cause| panic!("{} {cause:?}", sym.name))
        .iter()
        .any(|a| a.key.as_ref() == k)
}

fn compare(tu: &TuLinkage, keys: &[&[u8]]) {
    let mut known = Vec::new();
    let mut unknown = Vec::new();
    for (entity, e) in tu.entities.iter().enumerate() {
        match &e.symbols {
            Err(why) => unknown.push((entity, None, AttributionUnknown::SymbolSet(*why))),
            Ok(symbols) => {
                for (i, s) in symbols.iter().enumerate() {
                    match &s.attribution {
                        Err(why) => {
                            unknown.push((entity, Some(i), *why));
                        }
                        Ok(deps) => {
                            if deps.iter().any(|dep| keys.contains(&dep.key.as_ref())) {
                                known.push((entity, i));
                            }
                        }
                    }
                }
            }
        }
    }
    let all: Vec<_> = tu.undetermined().iter().map(|u| (u.entity, u.symbol, u.cause)).collect();
    assert_eq!(unknown, all);
    let unknown: Vec<_> =
        tu.undetermined().iter().filter(|u| u.original_keys.may_depend_on(keys)).collect();
    match tu.symbols_depending_on(keys) {
        DependencyMatches::Complete(v) => {
            assert!(unknown.is_empty());
            assert_eq!(known, v);
        }
        DependencyMatches::Partial { dependents, undetermined } => {
            assert!(!unknown.is_empty());
            assert_eq!(known, dependents);
            assert_eq!(unknown, undetermined);
        }
    }
}

#[test]
fn retained_function_indexes_the_written_parameter_not_an_unrelated_use() {
    let src = "namespace legacy { struct FPClassTest {}; bool fneg(FPClassTest); }\nlegacy::FPClassTest unrelated();\n";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let old = key(&tu, "legacy::FPClassTest");
        let f = first(&tu, "legacy::fneg");
        assert!(meets(f, old));
        let dep = f.attribution.as_ref().unwrap().iter().find(|d| &*d.key == old).unwrap();
        let offsets = dep.occurrences.iter().map(|s| s.offset as usize).collect::<Vec<_>>();
        assert_eq!(offsets, vec![src.find("FPClassTest);").unwrap()]);
        assert!(dependency(first(&tu, "unrelated"), old).tag_conditional);
        let lookup = |ctx, name| {
            fe.ast
                .lookup_local(ctx, DeclName::ident(fe.ast.symbols().get(name).unwrap()))
                .single()
                .unwrap()
        };
        let ns = lookup(fe.ast.tu, "legacy");
        let moved = lookup(ns, "FPClassTest");
        let ns_key = decl_identity_key(fe.ast, fe.sm, ns, None).unwrap();
        assert!(meets(f, &ns_key));
        let mv = DeclIdentityMove::new(
            fe.ast,
            fe.sm,
            NamespaceRename { from: &["legacy"], to: &["acme"] },
            &[moved],
            &[],
        )
        .unwrap();
        let projected = attributed_linkage_names_after_move(fe, &mv);
        assert_ne!(key(&projected, "legacy::FPClassTest"), old);
        assert_eq!(first(&projected, "legacy::fneg"), f);
        compare(&projected, &[old]);
        compare(&tu, &[old, &ns_key, old]);
        compare(&tu, &[]);
        assert!(matches!(tu.symbols_depending_on(&[old]), DependencyMatches::Complete(_)));
    });
}

#[test]
fn prefixes_substitutions_template_arguments_and_derivation_of_tags() {
    let src = r#"
namespace ns {
  struct Plain {};
  struct [[gnu::abi_tag("v2")]] Tagged {};
  template<class T> struct Box {};
  template<template<class> class TT, class T> struct Use {};
  struct Outer { struct Inner {}; void g(Inner,Inner,Plain,Plain); };
  void repeated(Plain,Plain,Plain);
  Plain ignored();
  Tagged derived();
  void nested(Box<Plain>,Use<Box,Plain>);
  void ttp(Use<Box,int>);
  template<class T> Plain build(T);
  extern template Plain build<int>(int);
}
"#;
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let plain = key(&tu, "ns::Plain");
        let tagged = key(&tu, "ns::Tagged");
        let repeated = first(&tu, "ns::repeated");
        assert!(repeated.name.contains("S_") && repeated.name.contains("S0_"), "{repeated:?}");
        assert!(meets(repeated, plain));
        let uses =
            repeated.attribution.as_ref().unwrap().iter().find(|d| &*d.key == plain).unwrap();
        assert_eq!(uses.occurrences.len(), 3, "{uses:?}");
        assert!(dependency(first(&tu, "ns::ignored"), plain).tag_conditional);
        let derived = first(&tu, "ns::derived");
        assert!(derived.name.contains("B2v2") && meets(derived, tagged));
        let member = first(&tu, "ns::Outer::g");
        assert!(meets(member, key(&tu, "ns::Outer")));
        assert!(meets(member, key(&tu, "ns::Outer::Inner")));
        let nested = first(&tu, "ns::nested");
        assert!(meets(nested, plain));
        let lookup = |ctx, name| {
            fe.ast
                .lookup_local(ctx, DeclName::ident(fe.ast.symbols().get(name).unwrap()))
                .single()
                .unwrap()
        };
        let namespace = lookup(fe.ast.tu, "ns");
        let template = lookup(namespace, "Box");
        let box_key = decl_identity_key(fe.ast, fe.sm, template, None).unwrap();
        let ttp = first(&tu, "ns::ttp");
        assert!(meets(ttp, &box_key));
        assert!(!meets(ttp, plain));
        compare(&tu, &[&box_key, plain]);
        assert!(
            tu.entities
                .iter()
                .filter_map(|e| e.symbols.as_ref().ok())
                .flatten()
                .any(|s| s.name.contains("5build") && meets(s, plain))
        );
        let keys: Vec<_> = tu.entities.iter().filter_map(|e| e.key.as_deref()).collect();
        for k in &keys {
            compare(&tu, &[k]);
        }
        compare(&tu, &keys);
        let old = linkage_names(fe, None);
        for (a, b) in tu.entities.iter().zip(&old.entities) {
            assert_eq!(a.key, b.key);
            assert_eq!(a.emission, b.emission);
            let info = |e: &LinkageEntity| {
                e.symbols
                    .as_ref()
                    .map(|set| {
                        set.iter()
                            .map(|s| (s.name.clone(), s.variant, s.emission))
                            .collect::<Vec<_>>()
                    })
                    .map_err(|why| *why)
            };
            assert_eq!(info(a), info(b));
        }
    });
}

#[test]
fn special_names_use_the_same_inverted_index() {
    parse(
        "namespace n { struct T {virtual ~T();}; T::~T(){} int create(); inline int x=create(); thread_local int y=create(); inline int& get(T){static int a=create();return a;} }",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            for (name, kind) in [
                ("n::T", LinkageVariant::VTable),
                ("n::T", LinkageVariant::TypeInfo),
                ("n::x", LinkageVariant::Guard),
                ("n::y", LinkageVariant::TlsInit),
                ("n::y", LinkageVariant::TlsWrapper),
                ("n::get", LinkageVariant::StaticLocal),
                ("n::get", LinkageVariant::Guard),
            ] {
                let entity = row(&tu, name);
                let symbol =
                    entity.symbols.as_ref().unwrap().iter().find(|s| s.variant == kind).unwrap();
                let k = key(&tu, name);
                assert!(meets(symbol, k));
                if name == "n::get" {
                    assert!(meets(symbol, key(&tu, "n::T")));
                }
                compare(&tu, &[k]);
            }
        },
    );
}

#[test]
fn partial_is_explicit_for_missing_evidence() {
    parse("struct T {}; void f(T);", false, |fe| {
        let tu = attributed_linkage_names(fe, None);
        assert_eq!(first(&tu, "f").attribution, Err(AttributionUnknown::MissingWrittenRefs));
        compare(&tu, &[key(&tu, "T")]);
        let old = linkage_names(fe, None);
        assert_eq!(first(&old, "f").attribution, Err(AttributionUnknown::NotRequested));
        compare(&old, &[key(&tu, "T")]);
    });
}

#[test]
fn fixed_names_and_unclassifiable_entities_do_not_hide_known_matches() {
    let src = r#"
struct T {};
extern "C" void c_api(T);
void fixed(T) asm("old_export");
void client(T);
extern "C" int original(){return 0;}
extern "C" int alternate() __attribute__((alias("original")));
"#;
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let t = key(&tu, "T");
        assert!(!meets(first(&tu, "c_api"), t));
        assert!(first(&tu, "fixed").attribution.as_ref().unwrap().is_empty());
        let DependencyMatches::Partial { dependents, undetermined } = tu.symbols_depending_on(&[t])
        else {
            panic!("alias was silently omitted");
        };
        assert_eq!(dependents.len(), 1);
        assert_eq!(&*tu.entities[dependents[0].0].qualified_name, "client");
        assert!(undetermined.iter().any(|r| matches!(r.cause, AttributionUnknown::SymbolSet(_))
            && &*tu.entities[r.entity].qualified_name == "alternate"));
        compare(&tu, &[t]);
    });
}

#[test]
fn standard_substitution_keeps_the_implicit_namespace_and_template_arguments() {
    let src = r"
namespace std {
template<class> struct allocator {};
template<class> struct char_traits {};
template<class, class, class> struct basic_string {};
}
void compressed(std::basic_string<char,std::char_traits<char>,std::allocator<char>>);
";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let s = first(&tu, "compressed");
        assert!(s.name.ends_with("Ss"), "{s:?}");
        let lookup = |ctx, name| {
            fe.ast
                .lookup_local(ctx, DeclName::ident(fe.ast.symbols().get(name).unwrap()))
                .single()
                .unwrap()
        };
        let std_ns = lookup(fe.ast.tu, "std");
        for dep in [
            std_ns,
            lookup(std_ns, "basic_string"),
            lookup(std_ns, "char_traits"),
            lookup(std_ns, "allocator"),
        ] {
            let key = decl_identity_key(fe.ast, fe.sm, dep, None).unwrap();
            assert!(meets(s, &key));
            compare(&tu, &[&key]);
        }
    });
}

#[test]
fn bound_dependent_name_uses_the_encoded_argument() {
    let src = r"
struct P { using type=int; };
template<class T> typename T::type get(T);
extern template int get<P>(P);
void known(P);
";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let k = key(&tu, "P");
        compare(&tu, &[k]);
        let DependencyMatches::Complete(dependents) = tu.symbols_depending_on(&[k]) else {
            panic!("bound signature was not attributed: {tu:?}");
        };
        for name in ["known", "get"] {
            assert!(
                dependents.iter().any(|&(e, _)| tu.entities[e].qualified_name.as_ref() == name)
            );
        }
    });
}

#[test]
fn a_repeated_result_and_body_do_not_supply_parameter_spellings() {
    let src = "namespace n { struct T {}; } n::T twice(n::T x) { return n::T{}; }";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let f = first(&tu, "twice");
        let ty = key(&tu, "n::T");
        let dep = f.attribution.as_ref().unwrap().iter().find(|a| a.key.as_ref() == ty).unwrap();
        assert_eq!(dep.occurrences.len(), 1);
        assert_eq!(dep.occurrences[0].offset as usize, src.find("T x").unwrap());
    });
}

fn dependency<'a>(sym: &'a LinkageSymbol, key: &[u8]) -> &'a kiln_driver::LinkageDependency {
    sym.attribution
        .as_ref()
        .unwrap()
        .iter()
        .find(|d| d.key.as_ref() == key)
        .unwrap_or_else(|| panic!("missing dependency in {sym:?}"))
}

fn offsets(sym: &LinkageSymbol, key: &[u8]) -> Vec<u32> {
    let dep = dependency(sym, key);
    assert!(!dep.tag_conditional);
    let mut values = dep.occurrences.iter().map(|site| site.offset).collect::<Vec<_>>();
    values.sort_unstable();
    values
}

#[test]
fn a_destination_can_add_an_implicit_tag_to_a_previously_plain_name() {
    for destination in ["", r#"namespace b { inline namespace [[gnu::abi_tag("t")]] v {} }"#] {
        let src = format!(
            "namespace a {{ struct R {{}}; template<class T> struct Box {{}}; }} {destination}
            a::R make(); extern a::R var; a::R var; a::Box<a::R> box();"
        );
        parse(&src, true, |fe| {
            let tu = attributed_linkage_names(fe, None);
            let moved = key(&tu, "a::R");
            compare(&tu, &[moved]);
            let matches = match tu.symbols_depending_on(&[moved]) {
                DependencyMatches::Complete(rows)
                | DependencyMatches::Partial { dependents: rows, .. } => rows,
            };
            for (what, before, count) in
                [("make", "_Z4makev", 1), ("var", "var", 2), ("box", "_Z3boxv", 1)]
            {
                let symbol = first(&tu, what);
                assert_eq!(&*symbol.name, before);
                assert!(
                    matches
                        .iter()
                        .any(|&(i, j)| tu.entities[i].symbols.as_ref().unwrap()[j].name
                            == symbol.name)
                );
                let dep = dependency(symbol, moved);
                assert!(dep.tag_conditional);
                assert_eq!(dep.occurrences.len(), count, "{what} {dep:?}");
                for site in &*dep.occurrences {
                    assert!(src[site.offset as usize..].starts_with('R'));
                }
            }
        });
    }
    let post = r#"namespace a { template<class T> struct Box {}; }
        namespace b { inline namespace [[gnu::abi_tag("t")]] v { struct R {}; } }
        b::R make(); extern b::R var; b::R var; a::Box<b::R> box();"#;
    parse(post, true, |fe| {
        let tu = linkage_names(fe, None);
        assert_eq!(&*first(&tu, "make").name, "_Z4makeB1tv");
        assert_eq!(&*first(&tu, "var").name, "_Z3varB1t");
        assert_eq!(&*first(&tu, "box").name, "_Z3boxB1tv");
    });
}

#[test]
fn a_prefix_does_not_turn_result_types_into_written_components() {
    parse(
        "namespace a { struct S { S f(S) const; static S make(); }; S S::f(S) const { return {}; } S S::make() { return {}; } }",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            let s = key(&tu, "a::S");
            assert_eq!(offsets(first(&tu, "a::S::make"), s), [92]);
            assert_eq!(offsets(first(&tu, "a::S::f"), s), [29, 61, 66]);
        },
    );
}

#[test]
fn a_parameter_excludes_its_default_argument_and_the_exception_specification() {
    parse(
        "namespace a { struct S {}; } void f(a::S s = a::S{}) noexcept(sizeof(a::S) > 0);",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            assert_eq!(offsets(first(&tu, "f"), key(&tu, "a::S")), [39]);
        },
    );
}

#[test]
fn explicit_instantiations_have_their_own_written_and_deduced_argument_sites() {
    parse(
        "namespace a { struct S {}; } template<class T> void t(T) {} template void t<a::S>(a::S); template void t(a::S*);",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            let s = key(&tu, "a::S");
            let symbol = |name: &str| {
                tu.entities
                    .iter()
                    .filter_map(|e| e.symbols.as_ref().ok())
                    .flatten()
                    .find(|sym| &*sym.name == name)
                    .unwrap()
            };
            assert_eq!(offsets(symbol("_Z1tIN1a1SEEvT_"), s), [79, 85]);
            assert_eq!(offsets(symbol("_Z1tIPN1a1SEEvT_"), s), [108]);
        },
    );
}

#[test]
fn a_tag_trial_keeps_only_the_result_site_outside_the_exception_operand() {
    let src = "namespace a { struct S {}; } a::S h() noexcept(sizeof(a::S) > 0);";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let dep = dependency(first(&tu, "h"), key(&tu, "a::S"));
        assert!(dep.tag_conditional);
        let sites = dep.occurrences.iter().map(|site| site.offset as usize).collect::<Vec<_>>();
        assert_eq!(sites, [src.find("S h(").unwrap()]);
    });
}

fn named_symbol<'a>(tu: &'a TuLinkage, name: &str) -> &'a LinkageSymbol {
    tu.entities
        .iter()
        .filter_map(|e| e.symbols.as_ref().ok())
        .flatten()
        .find(|sym| sym.name.as_ref() == name)
        .unwrap_or_else(|| panic!("missing {name}"))
}

#[test]
fn declarator_arguments_and_class_prefixes_keep_their_written_sites() {
    // Pin the original sites, including both the argument and the
    // substituted parameter in the explicit specialization of t.
    let src = "namespace a { struct S {}; } template<class T> void t(T) {} template<> void t<a::S>(a::S) {} template<class T> void u() {} template<> void u<a::S>() {} template<class T> int vt = 0; template<> int vt<a::S> = 1; template<class T> struct C { void m(); }; template<> void C<a::S>::m() {}";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let s = key(&tu, "a::S");
        for (name, expected) in [
            ("_Z1tIN1a1SEEvT_", &[81, 87][..]),
            ("_Z1uIN1a1SEEvv", &[144][..]),
            ("_Z2vtIN1a1SEE", &[203][..]),
            ("_ZN1CIN1a1SEE1mEv", &[274][..]),
        ] {
            assert_eq!(offsets(named_symbol(&tu, name), s), expected, "{name}");
        }
        compare(&tu, &[s]);
    });
}

#[test]
fn conversion_type_is_written_in_the_name_on_both_declarations() {
    parse(
        "namespace a { struct S {}; } struct X { operator a::S(); }; X::operator a::S() { return {}; }",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            let s = key(&tu, "a::S");
            assert_eq!(offsets(named_symbol(&tu, "_ZN1XcvN1a1SEEv"), s), [52, 75]);
            compare(&tu, &[s]);
        },
    );
}

#[test]
fn a_template_template_argument_has_its_own_specialization_site() {
    parse(
        "namespace a { template<class> struct Box {}; } template<template<class> class TT> void g() {} template<> void g<a::Box>() {}",
        true,
        |fe| {
            let tu = attributed_linkage_names(fe, None);
            let ast = fe.ast;
            let lookup = |ctx, name| {
                ast.lookup_local(ctx, DeclName::ident(ast.symbols().get(name).unwrap()))
                    .single()
                    .unwrap()
            };
            let template = lookup(lookup(ast.tu, "a"), "Box");
            let k = decl_identity_key(ast, fe.sm, template, None).unwrap();
            assert_eq!(offsets(named_symbol(&tu, "_Z1gIN1a3BoxEEvv"), &k), [115]);
            compare(&tu, &[&k]);
        },
    );
}

#[test]
fn nested_arguments_do_not_promote_results_initializers_or_bodies() {
    let src = "namespace a { struct S {}; template<class> struct Box {}; }
template<class T> struct C { a::S m(); };
template<> a::S C<a::Box<a::S>>::m() { return a::S{}; }
template<class T> int size = 0;
template<> int size<a::Box<a::S>> = sizeof(a::S);";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let s = key(&tu, "a::S");
        let mut sites = Vec::new();
        for sym in tu.entities.iter().filter_map(|e| e.symbols.as_ref().ok()).flatten() {
            if sym.name.contains("1mEv") || sym.name.contains("4sizeI") {
                sites.extend(offsets(sym, s));
            }
        }
        sites.sort_unstable();
        assert_eq!(
            sites.iter().map(|&n| n as usize).collect::<Vec<_>>(),
            src.match_indices("S>>").map(|(n, _)| n).collect::<Vec<_>>()
        );
        assert_eq!(sites.len(), 2);
    });
}

#[test]
fn nested_conversion_arguments_keep_the_enclosing_name_role() {
    let src = "namespace a { struct S {}; template<class> struct Box {}; }
struct X { operator a::Box<a::S>(); };
X::operator a::Box<a::S>() { return a::Box<a::S>{}; }";
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let s = key(&tu, "a::S");
        assert_eq!(offsets(named_symbol(&tu, "_ZN1XcvN1a3BoxINS0_1SEEEEv"), s), [90, 121]);
        compare(&tu, &[s]);
    });
}

#[path = "linkage_attribution/signatures.rs"]
mod signatures;

#[path = "linkage_attribution/families.rs"]
mod families;
