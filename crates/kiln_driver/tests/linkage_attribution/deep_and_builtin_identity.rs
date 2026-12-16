//! WP-5387. Deeply nested template instantiations certify cross-parse
//! identities and dependency bounds via an iterative, cycle-safe, budgeted
//! encoder, while exponential-shape DAGs fail closed within milliseconds and
//! builtin templates are admitted only when absent from the emitted ABI
//! signature.

use std::fmt::Write as _;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kiln_abi::emission::Unknown;
use kiln_ast::names::DeclName;
use kiln_driver::{
    AttributionUnknown, DeclIdentityMove, DependencyBound, DependencyMatches, LinkageUnknown,
    NamespaceRename, TuLinkage, attributed_linkage_names, attributed_linkage_names_after_move,
    decl_identity_key, linkage_names,
};

use super::{compare, key, parse, parse_with_standard, row};

const MOVE: NamespaceRename<'static> = NamespaceRename { from: &["legacy"], to: &["acme"] };

fn find_ending<'a>(tu: &'a TuLinkage, suffix: &str) -> &'a kiln_driver::LinkageEntity {
    tu.entities
        .iter()
        .find(|e| e.qualified_name.ends_with(suffix))
        .unwrap_or_else(|| panic!("missing entity ending with {suffix}"))
}

/// Deeply nested template instantiations (depths 30, 60, and 200) whose
/// arguments never reference the moved namespace certify cleanly and remain
/// independent of `legacy -> acme` at both compat 19 and 22.
#[test]
fn deep_nest_unrelated_to_moved_namespace_certifies() {
    for depth in [30usize, 60, 200] {
        let src = format!(
            "namespace fixed {{
               template <typename T> struct Box {{ int f() {{ return 1; }} }};
               template <int N, typename T> struct Nest {{ using type = typename Nest<N - 1, Box<T>>::type; }};
               template <typename T> struct Nest<0, T> {{ using type = T; }};
             }}
             namespace legacy {{ int ok = 1; }}
             int use() {{ fixed::Nest<{depth}, int>::type b; return b.f() + legacy::ok; }}"
        );
        let pre_keys = Mutex::new(Vec::<(Box<[u8]>, Box<str>)>::new());
        parse_with_standard(&src, "c++17", true, |fe| {
            let before = attributed_linkage_names(fe, None);
            assert!(
                before.undetermined().is_empty(),
                "depth={depth} unexpected undetermined: {:?}",
                before.undetermined()
            );
            let f_ent = find_ending(&before, "::f");
            let f_key = f_ent.key.as_deref().expect("certified key for deep f");
            let f_syms = f_ent.symbols.as_ref().expect("certified symbols for deep f");
            assert_eq!(f_syms.len(), 1);

            let ok_key = key(&before, "legacy::ok");
            let DependencyMatches::Complete(deps) = before.symbols_depending_on(&[ok_key]) else {
                panic!("depth={depth}: expected Complete dependency query");
            };
            let f_idx = before.entities.iter().position(|e| e.decl == f_ent.decl).unwrap();
            assert!(
                !deps.iter().any(|&(e, _)| e == f_idx),
                "depth={depth}: unrelated deep f must not depend on legacy::ok"
            );
            compare(&before, &[ok_key]);

            // Projected under rename `legacy -> acme` and selective `DeclIdentityMove`.
            let renamed = attributed_linkage_names(fe, Some(MOVE));
            assert!(renamed.undetermined().is_empty());
            let f_ren = find_ending(&renamed, "::f");
            assert_eq!(f_ren.key.as_deref(), Some(f_key));

            let legacy_ns = fe
                .ast
                .lookup_local(fe.ast.tu, DeclName::ident(fe.ast.symbols().get("legacy").unwrap()))
                .single()
                .unwrap();
            let plan = DeclIdentityMove::new(fe.ast, fe.sm, MOVE, &[legacy_ns], &[]).unwrap();
            let moved = attributed_linkage_names_after_move(fe, &plan);
            assert!(moved.undetermined().is_empty());
            let f_mv = find_ending(&moved, "::f");
            assert_eq!(f_mv.key.as_deref(), Some(f_key));

            pre_keys.lock().unwrap().push((f_key.into(), f_syms[0].name.clone()));
        });
        let expected = pre_keys.into_inner().unwrap();
        parse_with_standard(&src.replace("legacy", "acme"), "c++17", true, |fe| {
            let after = linkage_names(fe, None);
            let f_after = find_ending(&after, "::f");
            let f_after_key = f_after.key.as_deref().unwrap();
            let f_after_sym = &f_after.symbols.as_ref().unwrap()[0].name;
            assert!(
                expected.iter().all(|(k, s)| k.as_ref() == f_after_key && s == f_after_sym),
                "depth={depth}: unrelated deep key/symbol must remain invariant across move"
            );
        });
    }
}

/// Deeply nested instantiations (depths 60 and 200) whose innermost argument
/// or wrapper template belongs to `legacy` stay certified AND dependent on
/// `legacy -> acme`, with projected keys matching the post-edit parse.
#[test]
fn deep_nest_referencing_moved_namespace_stays_dependent() {
    for depth in [60usize, 200] {
        let src = format!(
            "namespace fixed {{
               template <typename T> struct Box {{ int f() {{ return 1; }} }};
               template <int N, typename T> struct Nest {{ using type = typename Nest<N - 1, Box<T>>::type; }};
               template <typename T> struct Nest<0, T> {{ using type = T; }};
             }}
             namespace legacy {{ struct Tag {{}}; }}
             int use() {{ fixed::Nest<{depth}, legacy::Tag>::type b; return b.f(); }}"
        );
        let projected = Mutex::new(Vec::<(Box<[u8]>, Box<[u8]>, Box<str>)>::new());
        parse_with_standard(&src, "c++17", true, |fe| {
            let before = attributed_linkage_names(fe, None);
            assert!(before.undetermined().is_empty(), "depth={depth}: {:?}", before.undetermined());
            let tag_key = key(&before, "legacy::Tag");
            let f_ent = find_ending(&before, "::f");
            let f_idx = before.entities.iter().position(|e| e.decl == f_ent.decl).unwrap();
            let f_orig_key = f_ent.key.as_deref().unwrap();
            let f_orig_sym = &f_ent.symbols.as_ref().unwrap()[0].name;

            let DependencyMatches::Complete(deps) = before.symbols_depending_on(&[tag_key]) else {
                panic!("depth={depth}: expected Complete dependency query");
            };
            assert!(
                deps.iter().any(|&(e, _)| e == f_idx),
                "depth={depth}: deep f referencing legacy::Tag must depend on legacy::Tag"
            );
            compare(&before, &[tag_key]);

            let renamed = attributed_linkage_names(fe, Some(MOVE));
            assert!(renamed.undetermined().is_empty());
            let f_proj_key = find_ending(&renamed, "::f").key.as_deref().unwrap();
            assert_ne!(f_proj_key, f_orig_key, "depth={depth}: moving legacy::Tag must change key");

            projected.lock().unwrap().push((
                f_orig_key.into(),
                f_proj_key.into(),
                f_orig_sym.clone(),
            ));
        });
        let saved = projected.into_inner().unwrap();
        parse_with_standard(&src.replace("legacy", "acme"), "c++17", true, |fe| {
            let after = linkage_names(fe, None);
            let f_after = find_ending(&after, "::f");
            let f_after_key = f_after.key.as_deref().unwrap();
            let f_after_sym = &f_after.symbols.as_ref().unwrap()[0].name;
            assert!(
                saved.iter().all(|(_, proj, orig_sym)| {
                    proj.as_ref() == f_after_key && orig_sym != f_after_sym
                }),
                "depth={depth}: projected key must match post-move key and symbol must change"
            );
        });
    }
}

/// Exponential-shape function-pointer alias DAGs, `requires`-expression type
/// DAGs, and record template DAGs at `n = 20` and `n = 30` fail closed to
/// `None` / `SymbolSet(Identity)` within the identity budget in well under
/// 500 ms.
#[test]
fn exponential_dags_fail_closed_within_budget() {
    const BUDGET_LIMIT: Duration = Duration::from_millis(500);

    for n in [20usize, 30] {
        // 1. Function-pointer alias DAG.
        let mut fn_ptr_src = String::from("using F0 = void(*)(int);\n");
        for k in 1..=n {
            let _ = writeln!(fn_ptr_src, "using F{k} = void(*)(F{}, F{});", k - 1, k - 1);
        }
        let _ = writeln!(fn_ptr_src, "void f(F{n}) {{}}");

        parse(&fn_ptr_src, true, |fe| {
            let f_decl = fe
                .ast
                .lookup_local(fe.ast.tu, DeclName::ident(fe.ast.symbols().get("f").unwrap()))
                .single()
                .unwrap();
            let t0 = Instant::now();
            assert!(
                decl_identity_key(fe.ast, fe.sm, f_decl, None).is_none(),
                "fn-ptr DAG n={n} must fail closed"
            );
            let key_elapsed = t0.elapsed();
            assert!(
                key_elapsed < BUDGET_LIMIT,
                "fn-ptr DAG n={n} decl_identity_key took {key_elapsed:?}"
            );

            let t1 = Instant::now();
            let tu = attributed_linkage_names(fe, None);
            let attr_elapsed = t1.elapsed();
            assert!(
                attr_elapsed < BUDGET_LIMIT,
                "fn-ptr DAG n={n} attributed_linkage_names took {attr_elapsed:?}"
            );
            let f_ent = row(&tu, "f");
            assert!(f_ent.key.is_none());
            assert_eq!(f_ent.symbols, Err(LinkageUnknown::Identity));
            let f_idx = tu.entities.iter().position(|e| e.decl == f_ent.decl).unwrap();
            let u = tu.undetermined().iter().find(|u| u.entity == f_idx).expect("undetermined f");
            assert_eq!(u.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Identity));
            assert_eq!(u.original_keys, DependencyBound::Uncertified);
        });

        // 2. `requires`-expression type DAG.
        let mut req_src =
            String::from("template <class A, class B> struct P {};\nusing T0 = P<int, int>;\n");
        for k in 1..=n {
            let _ = writeln!(req_src, "using T{k} = P<T{}, T{}>;", k - 1, k - 1);
        }
        let _ = writeln!(
            req_src,
            "template <class X> requires requires {{ typename T{n}; }} void f(X) {{}}\n\
             void use() {{ f(1); }}"
        );

        parse(&req_src, true, |fe| {
            let t0 = Instant::now();
            let tu = attributed_linkage_names(fe, None);
            let attr_elapsed = t0.elapsed();
            assert!(
                attr_elapsed < BUDGET_LIMIT,
                "requires DAG n={n} attributed_linkage_names took {attr_elapsed:?}"
            );
            let f_ent = find_ending(&tu, "f");
            assert!(f_ent.key.is_none(), "requires DAG n={n} must fail closed");
            assert_eq!(f_ent.symbols, Err(LinkageUnknown::Identity));
            let t1 = Instant::now();
            assert!(decl_identity_key(fe.ast, fe.sm, f_ent.decl, None).is_none());
            let key_elapsed = t1.elapsed();
            assert!(key_elapsed < BUDGET_LIMIT);
            let f_idx = tu.entities.iter().position(|e| e.decl == f_ent.decl).unwrap();
            let u = tu.undetermined().iter().find(|u| u.entity == f_idx).expect("undetermined f");
            assert_eq!(u.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Identity));
            assert_eq!(u.original_keys, DependencyBound::Uncertified);
        });

        // 3. Record template specialization DAG as parameter type.
        let mut pair_src = String::from(
            "namespace fixed {\n\
             template <typename A, typename B> struct Pair {};\n\
             using P0 = Pair<int, int>;\n",
        );
        for k in 1..=n {
            let _ = writeln!(pair_src, "using P{k} = Pair<P{}, P{}>;", k - 1, k - 1);
        }
        let _ = writeln!(pair_src, "}}\nvoid f(fixed::P{n} *) {{}}");
        parse_with_standard(&pair_src, "c++17", true, |fe| {
            let f_decl = fe
                .ast
                .lookup_local(fe.ast.tu, DeclName::ident(fe.ast.symbols().get("f").unwrap()))
                .single()
                .unwrap();
            let t0 = Instant::now();
            assert!(decl_identity_key(fe.ast, fe.sm, f_decl, None).is_none());
            let key_elapsed = t0.elapsed();
            let t1 = Instant::now();
            let tu = attributed_linkage_names(fe, None);
            let attr_elapsed = t1.elapsed();
            assert!(key_elapsed < BUDGET_LIMIT, "Pair DAG n={n} key took {key_elapsed:?}");
            assert!(attr_elapsed < BUDGET_LIMIT, "Pair DAG n={n} attr took {attr_elapsed:?}");
            let f_ent = row(&tu, "f");
            assert!(f_ent.key.is_none());
            assert_eq!(f_ent.symbols, Err(LinkageUnknown::Identity));
            let f_idx = tu.entities.iter().position(|e| e.decl == f_ent.decl).unwrap();
            let u = tu.undetermined().iter().find(|u| u.entity == f_idx).expect("undetermined f");
            assert_eq!(u.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Identity));
            assert_eq!(u.original_keys, DependencyBound::Uncertified);
        });
    }
}

/// Selective move merging `legacy::Moved` into existing `acme` alongside
/// `acme::Keep` matches the independent post-edit parse byte-for-byte in both
/// argument orders (`Pair<acme::Keep, legacy::Moved>` and
/// `Pair<legacy::Moved, acme::Keep>`).
#[test]
fn selective_move_merge_parity() {
    let pre_src = "\
namespace fixed {
  template <typename A, typename B> struct Pair { int f() { return 1; } };
}
namespace acme { struct Keep {}; }
namespace legacy { struct Moved {}; struct Stay {}; }
int use_merge() {
  fixed::Pair<acme::Keep, legacy::Moved> p1;
  fixed::Pair<legacy::Moved, acme::Keep> p2;
  fixed::Pair<legacy::Moved, legacy::Stay> p3;
  return p1.f() + p2.f() + p3.f();
}
";
    let post_src = "\
namespace fixed {
  template <typename A, typename B> struct Pair { int f() { return 1; } };
}
namespace acme { struct Keep {}; struct Moved {}; }
namespace legacy { struct Stay {}; }
int use_merge() {
  fixed::Pair<acme::Keep, acme::Moved> p1;
  fixed::Pair<acme::Moved, acme::Keep> p2;
  fixed::Pair<acme::Moved, legacy::Stay> p3;
  return p1.f() + p2.f() + p3.f();
}
";
    let projected = Mutex::new(Vec::<Vec<Box<[u8]>>>::new());
    parse_with_standard(pre_src, "c++17", true, |fe| {
        let ast = fe.ast;
        let legacy_ns = ast
            .lookup_local(ast.tu, DeclName::ident(ast.symbols().get("legacy").unwrap()))
            .single()
            .unwrap();
        let moved_decl = ast
            .lookup_local(legacy_ns, DeclName::ident(ast.symbols().get("Moved").unwrap()))
            .single()
            .unwrap();
        let plan = DeclIdentityMove::new(ast, fe.sm, MOVE, &[moved_decl], &[]).unwrap();
        let tu = attributed_linkage_names_after_move(fe, &plan);
        assert!(tu.undetermined().is_empty(), "{:?}", tu.undetermined());
        let mut keys: Vec<Box<[u8]>> = tu
            .entities
            .iter()
            .filter(|e| e.qualified_name.ends_with("::f"))
            .map(|e| e.key.clone().expect("certified Pair::f key"))
            .collect();
        assert_eq!(keys.len(), 3);
        keys.sort();
        projected.lock().unwrap().push(keys);
    });
    let saved = projected.into_inner().unwrap();
    parse_with_standard(post_src, "c++17", true, |fe| {
        let after = linkage_names(fe, None);
        let mut keys: Vec<Box<[u8]>> = after
            .entities
            .iter()
            .filter(|e| e.qualified_name.ends_with("::f"))
            .map(|e| e.key.clone().expect("post-move Pair::f key"))
            .collect();
        assert_eq!(keys.len(), 3);
        keys.sort();
        assert!(saved.iter().all(|s| s == &keys), "projected keys must match post-edit keys");
    });
}

fn make_zippy_src(item_ns: &str) -> String {
    format!(
        "namespace seq {{
           template <typename T, T... Ns> struct IntSeq {{}};
           template <unsigned long... Ns> using IdxSeq = IntSeq<unsigned long, Ns...>;
           template <typename... Ts>
           using IdxSeqFor = __make_integer_seq<IntSeq, unsigned long, sizeof...(Ts)>;
         }}
         namespace fixed {{
           template <typename... Ts> struct Tuple {{}};
           template <unsigned long I, typename T> struct TupleElem;
           template <typename H, typename... Tail> struct TupleElem<0, Tuple<H, Tail...>> {{ using type = H; }};
           template <unsigned long I, typename H, typename... Tail>
           struct TupleElem<I, Tuple<H, Tail...>> : TupleElem<I - 1, Tuple<Tail...>> {{}};
           template <unsigned long I, typename... Ts>
           typename TupleElem<I, Tuple<Ts...>>::type &get_elem(Tuple<Ts...> &);
           template <unsigned long I, typename... Ts>
           const typename TupleElem<I, Tuple<Ts...>>::type &get_elem(const Tuple<Ts...> &);
           template <typename T> struct Range {{
             T *p;
             T *begin() {{ return p; }}
             T *end() {{ return p; }}
             const T *begin() const {{ return p; }}
             const T *end() const {{ return p; }}
           }};
           template <typename... Iters> struct zip_shortest {{
             Tuple<Iters...> iters;
             zip_shortest(Iters...) {{}}
           }};
           template <template <typename...> class ItType, typename TupleStorage, typename Seq>
           struct ZippyIter;
           template <template <typename...> class ItType, typename... Args, unsigned long... Ns>
           struct ZippyIter<ItType, Tuple<Args...>, seq::IdxSeq<Ns...>> {{
             using type = ItType<decltype(get_elem<Ns>(*(Tuple<Args...> *)0).begin())...>;
           }};
           template <template <typename...> class ItType, typename... Args, unsigned long... Ns>
           struct ZippyIter<ItType, const Tuple<Args...>, seq::IdxSeq<Ns...>> {{
             using type = ItType<decltype(get_elem<Ns>(*(const Tuple<Args...> *)0).begin())...>;
           }};
           template <template <typename...> class ItType, typename... Args>
           class zippy {{
             Tuple<Args...> storage;
             using IndexSequence = seq::IdxSeqFor<Args...>;
           public:
             using iterator = typename ZippyIter<ItType, decltype(storage), IndexSequence>::type;
             using const_iterator = typename ZippyIter<ItType, const decltype(storage), IndexSequence>::type;
             iterator begin() {{ return begin_impl(IndexSequence{{}}); }}
             const_iterator begin() const {{ return begin_impl(IndexSequence{{}}); }}
             iterator end() {{ return end_impl(IndexSequence{{}}); }}
             const_iterator end() const {{ return end_impl(IndexSequence{{}}); }}
           private:
             template <unsigned long... Ns>
             iterator begin_impl(seq::IdxSeq<Ns...>) {{ return iterator(get_elem<Ns>(storage).begin()...); }}
             template <unsigned long... Ns>
             const_iterator begin_impl(seq::IdxSeq<Ns...>) const {{ return const_iterator(get_elem<Ns>(storage).begin()...); }}
             template <unsigned long... Ns>
             iterator end_impl(seq::IdxSeq<Ns...>) {{ return iterator(get_elem<Ns>(storage).end()...); }}
             template <unsigned long... Ns>
             const_iterator end_impl(seq::IdxSeq<Ns...>) const {{ return const_iterator(get_elem<Ns>(storage).end()...); }}
           }};
         }}
         namespace legacy {{ struct Unrelated {{}}; }}
         namespace other {{ struct Item {{}}; }}
         int use_zippy(fixed::Range<{item_ns}::Item> &a, fixed::Range<{item_ns}::Item> &b) {{
           fixed::zippy<fixed::zip_shortest, fixed::Range<{item_ns}::Item> &, fixed::Range<{item_ns}::Item> &> z;
           const auto &cz = z;
           (void)z.begin();
           (void)cz.begin();
           (void)z.end();
           (void)cz.end();
           return 0;
         }}"
    )
}

/// Reduced `zippy::begin_impl` / `end_impl` shape: variadic class template with
/// reference-typed arguments, `decltype(storage)` member reference, builtin
/// template `__make_integer_seq` (`std::index_sequence_for`) that resolves away
/// during class-template instantiation, and `const` / non-`const` member
/// function templates taking `IntSeq<Ns...>`.
#[test]
fn zippy_builtin_template_member_identities_certify_and_track_moves() {
    // Case 1: `zippy` uses `other::Item`, unrelated to `legacy -> acme`.
    let unrelated_src = make_zippy_src("other");
    parse_with_standard(&unrelated_src, "c++17", true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        assert!(tu.undetermined().is_empty(), "{:?}", tu.undetermined());
        let impls: Vec<_> = tu
            .entities
            .iter()
            .filter(|e| {
                e.qualified_name.ends_with("::begin_impl")
                    || e.qualified_name.ends_with("::end_impl")
            })
            .collect();
        assert_eq!(impls.len(), 4, "expected const & non-const begin_impl and end_impl");
        for e in &impls {
            assert!(e.key.is_some(), "missing key for {}", e.qualified_name);
            let syms = e.symbols.as_ref().expect("certified symbols");
            assert_eq!(syms.len(), 1);
            assert!(syms[0].attribution.is_ok());
        }
        let unrel_key = key(&tu, "legacy::Unrelated");
        let DependencyMatches::Complete(deps) = tu.symbols_depending_on(&[unrel_key]) else {
            panic!("expected Complete");
        };
        assert!(deps.is_empty());
        compare(&tu, &[unrel_key]);

        let renamed = attributed_linkage_names(fe, Some(MOVE));
        assert!(renamed.undetermined().is_empty());
    });

    // Case 2: `zippy` uses `legacy::Item` — moving `legacy -> acme` marks all 4 impls dependent
    // and projects keys matching the independent post-move parse byte-for-byte.
    let dep_src = make_zippy_src("legacy").replace(
        "namespace legacy { struct Unrelated {}; }",
        "namespace legacy { struct Item {}; }",
    );
    let projected = Mutex::new(Vec::<Vec<Box<[u8]>>>::new());
    parse_with_standard(&dep_src, "c++17", true, |fe| {
        let before = attributed_linkage_names(fe, None);
        assert!(before.undetermined().is_empty(), "{:?}", before.undetermined());
        let item_key = key(&before, "legacy::Item");
        let DependencyMatches::Complete(deps) = before.symbols_depending_on(&[item_key]) else {
            panic!("expected Complete");
        };
        let impl_indices: Vec<usize> = before
            .entities
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.qualified_name.ends_with("::begin_impl")
                    || e.qualified_name.ends_with("::end_impl")
            })
            .map(|(i, _)| i)
            .collect();
        assert_eq!(impl_indices.len(), 4);
        for idx in impl_indices {
            assert!(
                deps.iter().any(|&(e, _)| e == idx),
                "zippy impl referencing legacy::Item must depend on legacy::Item"
            );
        }
        compare(&before, &[item_key]);

        let renamed = attributed_linkage_names(fe, Some(MOVE));
        assert!(renamed.undetermined().is_empty());
        let mut keys: Vec<Box<[u8]>> = renamed
            .entities
            .iter()
            .filter(|e| {
                e.qualified_name.ends_with("::begin_impl")
                    || e.qualified_name.ends_with("::end_impl")
            })
            .map(|e| e.key.clone().unwrap())
            .collect();
        keys.sort();
        projected.lock().unwrap().push(keys);
    });
    let saved = projected.into_inner().unwrap();
    parse_with_standard(&dep_src.replace("legacy", "acme"), "c++17", true, |fe| {
        let after = linkage_names(fe, None);
        let mut keys: Vec<Box<[u8]>> = after
            .entities
            .iter()
            .filter(|e| {
                e.qualified_name.ends_with("::begin_impl")
                    || e.qualified_name.ends_with("::end_impl")
            })
            .map(|e| e.key.clone().unwrap())
            .collect();
        keys.sort();
        assert!(saved.iter().all(|s| s == &keys));
    });
}

/// Function templates whose emitted mangled signature still contains a
/// builtin template (`std::index_sequence_for` / `__make_integer_seq`,
/// `__type_pack_element`) or `__integer_pack(...)` must remain refused
/// (`SymbolSet(Identity)` / `Uncertified`) at both compat 19 and 22.
#[test]
fn builtin_template_and_integer_pack_mangled_signatures_stay_refused() {
    let builtin_sig_src = "\
#include <utility>
namespace lib {
template <class... Rs> int seq_for(std::index_sequence_for<Rs...>) { return 0; }
template <class... Rs> int seq_for_pack(std::index_sequence_for<Rs...>, Rs &...rs) { return sizeof...(rs); }
template <class... Ts> struct Z { template <class... Us> int h(std::index_sequence_for<Us...>) { return 0; } };
template <class... Ts> __type_pack_element<0, Ts...> first_of(Ts... ts) { return {}; }
}
int use() {
  int a = 0;
  return lib::seq_for<int, char>(std::index_sequence<0, 1>{})
       + lib::seq_for_pack<int>(std::index_sequence<0>{}, a)
       + lib::Z<long>{}.h<int>(std::index_sequence<0>{})
       + lib::first_of<int, char>(1, 'c');
}
";
    parse(builtin_sig_src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        for suffix in ["::seq_for", "::seq_for_pack", "::h", "::first_of"] {
            let ent = find_ending(&tu, suffix);
            assert!(
                ent.key.is_none(),
                "{suffix} whose mangled signature contains a builtin template must stay unkeyable"
            );
            assert_eq!(
                ent.symbols,
                Err(LinkageUnknown::Identity),
                "{suffix} must return LinkageUnknown::Identity"
            );
            let idx = tu.entities.iter().position(|e| e.decl == ent.decl).unwrap();
            let u = tu
                .undetermined()
                .iter()
                .find(|u| u.entity == idx)
                .unwrap_or_else(|| panic!("expected undetermined row for {suffix}"));
            assert_eq!(u.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Identity));
            assert_eq!(u.original_keys, DependencyBound::Uncertified);
            assert_eq!(u.projected_keys, DependencyBound::Uncertified);
        }
    });

    // Dependent `__integer_pack(...)` expressions also stay refused.
    let int_pack_src = "\
namespace fixed {
  template <unsigned long... Ns> struct Seq {};
  template <unsigned long N>
  Seq<__integer_pack(N)...> make_seq() { return {}; }
}
int use_pack() {
  (void)fixed::make_seq<3>();
  return 0;
}
";
    parse_with_standard(int_pack_src, "c++17", true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let ms = row(&tu, "fixed::make_seq");
        assert!(ms.key.is_none());
        assert_eq!(ms.symbols, Err(LinkageUnknown::Identity));
        let idx = tu.entities.iter().position(|e| e.decl == ms.decl).unwrap();
        let u = tu.undetermined().iter().find(|u| u.entity == idx).expect("undetermined make_seq");
        assert_eq!(u.cause, AttributionUnknown::SymbolSet(LinkageUnknown::Identity));
        assert_eq!(u.original_keys, DependencyBound::Uncertified);
    });
}

/// Negative controls at depth 60: genuinely unresolved traces stay `Unresolved`
/// and `Uncertified`, and internal or local class arguments remain unkeyable.
#[test]
fn controls_stay_unknown_and_uncertified_at_depth() {
    // 1. Unresolved unqualified call inside a depth-60 instantiation signature stays Uncertified.
    let unresolved_src = "\
namespace fixed {
  template <typename U> int helper(U x) { return x; }
  template <typename T> struct Box {
    template <typename U> auto f(U u) -> decltype(helper(u)) { return helper(u); }
  };
  template <int N, typename T> struct Nest { using type = typename Nest<N - 1, Box<T>>::type; };
  template <typename T> struct Nest<0, T> { using type = T; };
}
namespace legacy { struct Item {}; }
int use_unresolved() { fixed::Nest<60, int>::type b; return b.f(1); }
";
    parse_with_standard(unresolved_src, "c++17", true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let f_ent = find_ending(&tu, "::f");
        assert!(f_ent.key.is_some(), "deep f itself has a certified key");
        let f_idx = tu.entities.iter().position(|e| e.decl == f_ent.decl).unwrap();
        let u = tu.undetermined().iter().find(|u| u.entity == f_idx).expect("unresolved f");
        assert_eq!(u.cause, AttributionUnknown::Unresolved);
        assert_eq!(u.original_keys, DependencyBound::Uncertified);
        let item_key = key(&tu, "legacy::Item");
        assert!(matches!(
            tu.symbols_depending_on(&[item_key]),
            DependencyMatches::Partial { undetermined, .. } if undetermined.contains(&u)
        ));
    });

    // 2. Internal-linkage and local-class arguments inside a depth-60 instantiation stay unkeyable.
    let internal_src = "\
namespace fixed {
  template <typename T> struct Box { int f() { return 1; } };
  template <int N, typename T> struct Nest { using type = typename Nest<N - 1, Box<T>>::type; };
  template <typename T> struct Nest<0, T> { using type = T; };
}
namespace { struct AnonLocal {}; }
inline int with_local() {
  struct FnLocal {};
  fixed::Nest<60, FnLocal>::type b;
  return b.f();
}
int use_internal() {
  fixed::Nest<60, AnonLocal>::type a;
  return a.f() + with_local();
}
";
    parse_with_standard(internal_src, "c++17", true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let f_sym = fe.ast.symbols().get("f").unwrap();
        let mut saw_unkeyable_f = 0usize;
        for d in fe.ast.decls.ids() {
            let n = fe.ast.decls.get(d);
            if n.kind() == kiln_ast::decl::DeclKind::CXXMethod
                && n.name().as_ident() == Some(f_sym)
                && fe.ast.member_spec_info(d).is_some()
                && decl_identity_key(fe.ast, fe.sm, d, None).is_none()
            {
                saw_unkeyable_f += 1;
            }
        }
        assert!(saw_unkeyable_f >= 2, "expected both AnonLocal and FnLocal deep f to be unkeyable");
        // The local class inside `inline int with_local()` is an emitted entity whose
        // identity cannot be formed cross-parse -> remains `SymbolSet(Identity)` + `Uncertified`.
        let fn_local_f = tu
            .undetermined()
            .iter()
            .find(|u| {
                u.cause == AttributionUnknown::SymbolSet(LinkageUnknown::Identity)
                    && tu.entities[u.entity].qualified_name.ends_with("::f")
            })
            .expect("FnLocal deep f must stay SymbolSet(Identity)");
        assert_eq!(fn_local_f.original_keys, DependencyBound::Uncertified);
    });
}

/// Anonymous subobjects inside a depth-60 wrapper retain
/// `Emission::Unknown(AnonymousSubobject)` while certifying their conservative
/// dependency bound and excluding unrelated moves.
#[test]
fn deep_anonymous_subobject_keeps_uncertain_emission_with_certified_bound() {
    let anon_deep_src = "\
struct NT { NT() {} NT(const NT &) {} ~NT() {} int v; };
namespace fixed {
  template <typename T> struct Box { int tag; };
  template <int N, typename T> struct Nest { using type = typename Nest<N - 1, Box<T>>::type; };
  template <typename T> struct Nest<0, T> { using type = T; };
  struct Holder {
    union {
      NT a;
      Nest<60, int>::type deep;
    };
  };
  int use_holder(Holder *h) { return h->deep.tag; }
}
namespace legacy { struct Item {}; }
";
    parse(anon_deep_src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        let item_key = key(&tu, "legacy::Item");
        let anon_rows: Vec<_> = tu
            .undetermined()
            .iter()
            .filter(|u| {
                u.cause
                    == AttributionUnknown::SymbolSet(LinkageUnknown::Emission(
                        Unknown::AnonymousSubobject,
                    ))
            })
            .collect();
        assert!(!anon_rows.is_empty());
        for u in &anon_rows {
            assert!(
                matches!(u.original_keys, DependencyBound::Certified(_)),
                "expected certified conservative bound for deep anonymous wrapper"
            );
            assert!(!u.original_keys.may_depend_on(&[item_key]));
        }
        assert!(matches!(tu.symbols_depending_on(&[item_key]), DependencyMatches::Complete(_)));
    });
}
