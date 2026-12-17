//! WP-5404. Cross-parse declaration identities and attribution for constrained
//! templates, including template-head `requires`-clauses, trailing
//! `requires`-clauses, type-constraints, type traits, and named-namespace
//! `const`/`constexpr` variables referenced in constraints.
use std::collections::BTreeSet;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Mutex;

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_ast::{Ast, DeclId};
use kiln_driver::{
    AttributionUnknown, DeclIdentityMove, DependencyBound, DependencyMatches, LinkageUnknown,
    NamespaceRename, attributed_linkage_names, attributed_linkage_names_after_move,
    decl_identity_key, linkage_names,
};

use super::{compare, first, key, meets, parse, row};

const MOVE: NamespaceRename<'static> = NamespaceRename { from: &["legacy"], to: &["mason"] };

fn find_local(ast: &Ast, owner: DeclId, name: &str) -> DeclId {
    let sym = ast.symbols().get(name).unwrap_or_else(|| panic!("missing symbol {name}"));
    ast.lookup_local(owner, DeclName::ident(sym))
        .single()
        .unwrap_or_else(|| panic!("missing {name} in {owner:?}"))
}

fn find_templates(ast: &Ast, name: &str) -> Vec<DeclId> {
    let sym = ast.symbols().get(name).unwrap_or_else(|| panic!("missing symbol {name}"));
    ast.decls
        .ids()
        .filter(|&d| {
            let n = ast.decls.get(d);
            n.kind() == DeclKind::FunctionTemplate
                && n.name().as_ident() == Some(sym)
                && ast.first(d) == d
        })
        .collect()
}

/// Compile `src` with `clang++-19` and `clang++-22` (when installed) and verify
/// that every expected mangled symbol appears in the emitted LLVM IR for both
/// compilers.
fn assert_clang_oracle(src: &str, expected_symbols: &[&str]) {
    for compat in [19, 22] {
        let clang = format!("clang++-{compat}");
        if Command::new(&clang).arg("--version").output().is_err() {
            continue;
        }
        let mut child = Command::new(&clang)
            .args(["-std=c++20", "-S", "-emit-llvm", "-x", "c++", "-", "-o", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| panic!("failed to spawn {clang}: {e}"));
        child.stdin.as_mut().unwrap().write_all(src.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{clang} failed on:\n{src}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let ir = String::from_utf8_lossy(&output.stdout);
        for &sym in expected_symbols {
            let needle = format!("@{sym}(");
            assert!(ir.contains(&needle), "{clang} IR missing `{needle}` for:\n{src}\nIR:\n{ir}");
        }
    }
}

/// Exact repro (`[basic.link]/3.1`, `[basic.link]/3.2`, `[basic.def.odr]`,
/// `[temp.constr.decl]`, `[temp.over.link]`): a function template constrained by
/// a named-namespace non-volatile `const` variable (`constexpr`, `const`,
/// `static constexpr`, `static const`, or `[[clang::internal_linkage]]
/// constexpr`) produces a certified identity, complete attribution, and exact
/// mangling matching `clang++-19` and `clang++-22`, while `inline constexpr`
/// stays distinct.
#[test]
fn requires_clause_namespace_const_repro_certifies_and_matches_clang_oracle() {
    let repro = "\
namespace legacy { constexpr int limit = 10; }
namespace unrelated { struct Tag {}; }
template <class T> requires (legacy::limit > 5) int take(T) { return 1; }
int use() { return take(1); }
";
    let expected_sym = "_Z4takeIiQgtL_ZN6legacyL5limitEELi5EEiT_";
    assert_clang_oracle(repro, &[expected_sym]);

    let repro_key = Mutex::new(None::<Box<[u8]>>);
    parse(repro, true, |fe| {
        let ast = fe.ast;
        let legacy = find_local(ast, ast.tu, "legacy");
        let limit = find_local(ast, legacy, "limit");
        let unrelated = find_local(ast, ast.tu, "unrelated");
        let take_tmpl = find_templates(ast, "take")[0];

        let tmpl_key = decl_identity_key(ast, fe.sm, take_tmpl, None)
            .expect("function template with requires-clause must have an identity key");
        let legacy_key = decl_identity_key(ast, fe.sm, legacy, None).unwrap();
        let limit_key = decl_identity_key(ast, fe.sm, limit, None)
            .expect("named-namespace constexpr var must have an identity key");
        let unrelated_key = decl_identity_key(ast, fe.sm, unrelated, None).unwrap();

        let tu = attributed_linkage_names(fe, None);
        assert!(tu.undetermined().is_empty(), "unexpected undetermined: {:?}", tu.undetermined());
        let ordinary = linkage_names(fe, None);
        assert_eq!(tu.entities.len(), ordinary.entities.len());

        let take_ent = row(&tu, "take");
        assert!(take_ent.key.is_some(), "take<int> must have a linkage key");
        let take_sym = first(&tu, "take");
        assert_eq!(take_sym.name.as_ref(), expected_sym);
        assert!(meets(take_sym, &legacy_key));
        assert!(meets(take_sym, &limit_key));
        assert!(!meets(take_sym, &unrelated_key));

        let take_idx = tu.entities.iter().position(|e| e.decl == take_ent.decl).unwrap();
        for query_key in [&*legacy_key, &*limit_key] {
            compare(&tu, &[query_key]);
            assert!(matches!(
                tu.symbols_depending_on(&[query_key]),
                DependencyMatches::Complete(rows) if rows == [(take_idx, 0)]
            ));
        }
        assert!(matches!(
            tu.symbols_depending_on(&[&unrelated_key]),
            DependencyMatches::Complete(rows) if rows.is_empty()
        ));

        let mut saved = repro_key.lock().unwrap();
        assert_eq!(*saved.get_or_insert_with(|| tmpl_key.clone()), tmpl_key);
    });

    // `const int`, `static constexpr int`, `static const int`, and
    // `[[clang::internal_linkage]] constexpr int` all give identical internal
    // linkage and identical Itanium mangling (`[basic.link]/3.1`,
    // `[basic.link]/3.2`, `[basic.def.odr]`), so they share `baseline`, while
    // `inline constexpr int` has external linkage and must produce a distinct
    // key matching `_ZN6legacy5limitE` vs `_ZN6legacyL5limitE`.
    let internal_const_variants = [
        ("const_int", repro.replace("constexpr int limit", "const int limit")),
        (
            "static_constexpr_int",
            repro.replace("constexpr int limit", "static constexpr int limit"),
        ),
        ("static_const_int", repro.replace("constexpr int limit", "static const int limit")),
        (
            "internal_linkage_constexpr_int",
            repro.replace("constexpr int limit", "[[clang::internal_linkage]] constexpr int limit"),
        ),
    ];
    let inline_src = repro.replace("constexpr int limit", "inline constexpr int limit");
    let inline_sym = "_Z4takeIiQgtL_ZN6legacy5limitEELi5EEiT_";
    for (_, variant_src) in &internal_const_variants {
        assert_clang_oracle(variant_src, &[expected_sym]);
    }
    assert_clang_oracle(&inline_src, &[inline_sym]);

    let baseline = repro_key.into_inner().unwrap().unwrap();
    for (label, variant_src) in &internal_const_variants {
        parse(variant_src, true, |fe| {
            let take_tmpl = find_templates(fe.ast, "take")[0];
            assert_eq!(
                decl_identity_key(fe.ast, fe.sm, take_tmpl, None).unwrap(),
                baseline,
                "{label}: must share tag-3 internal-const identity key"
            );
            let tu = attributed_linkage_names(fe, None);
            assert!(tu.undetermined().is_empty(), "{label}: {:?}", tu.undetermined());
            assert_eq!(first(&tu, "take").name.as_ref(), expected_sym, "{label}");
        });
    }
    parse(&inline_src, true, |fe| {
        let take_tmpl = find_templates(fe.ast, "take")[0];
        assert_ne!(
            decl_identity_key(fe.ast, fe.sm, take_tmpl, None).unwrap(),
            baseline,
            "inline constexpr (external) must not collide with namespace-const (internal) key"
        );
        let tu = attributed_linkage_names(fe, None);
        assert!(tu.undetermined().is_empty());
        assert_eq!(first(&tu, "take").name.as_ref(), inline_sym);
    });
}

/// Global-scope and inline-namespace `constexpr` constants also certify
/// cleanly, project across namespace moves, and match clang-19/22
/// (`[basic.link]/3.2`, `[namespace.def]`, `[temp.over.link]`).
#[test]
fn global_and_inline_namespace_const_constraints_certify() {
    let global_src = "\
constexpr int limit = 10;
template <class T> requires (limit > 5) int take(T) { return 1; }
int use() { return take(1); }
";
    let global_sym = "_Z4takeIiQgtL_ZL5limitELi5EEiT_";
    assert_clang_oracle(global_src, &[global_sym]);
    parse(global_src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        assert!(tu.undetermined().is_empty());
        assert_eq!(first(&tu, "take").name.as_ref(), global_sym);
    });

    let inline_ns_pre = "\
namespace legacy { inline namespace v1 { constexpr int limit = 10; } }
template <class T> requires (legacy::limit > 5) int take(T) { return 1; }
int use() { return take(1); }
";
    let inline_ns_post = inline_ns_pre.replace("legacy", "mason");
    let projected_inline = Mutex::new(Vec::<Box<[u8]>>::new());
    parse(inline_ns_pre, true, |fe| {
        let take_tmpl = find_templates(fe.ast, "take")[0];
        let k = decl_identity_key(fe.ast, fe.sm, take_tmpl, Some(MOVE)).unwrap();
        projected_inline.lock().unwrap().push(k);
    });
    let saved_inline = projected_inline.into_inner().unwrap();
    parse(&inline_ns_post, true, |fe| {
        let take_tmpl = find_templates(fe.ast, "take")[0];
        let k = decl_identity_key(fe.ast, fe.sm, take_tmpl, None).unwrap();
        assert!(saved_inline.iter().all(|p| p == &k));
    });
}

/// Changing the constraint literal, operator, polarity, or referenced
/// namespace produces distinct keys (`[temp.over.link]/6-7`,
/// `[temp.constr.decl]`), and both `NamespaceRename` and selective
/// `DeclIdentityMove` project keys to match the post-move parse.
#[test]
fn constraint_expression_changes_and_namespace_moves_change_keys() {
    let base = "\
namespace legacy {
  constexpr int limit = 10;
  struct Tag {};
  struct Other {};
}
template <class T> requires (legacy::limit > 5) int take(T) { return 1; }
int use() { return take(1); }
";
    let variants = [
        ("base", base.to_owned()),
        ("diff_literal", base.replace("legacy::limit > 5", "legacy::limit > 6")),
        ("diff_op", base.replace("legacy::limit > 5", "legacy::limit >= 5")),
        ("negated", base.replace("legacy::limit > 5", "!(legacy::limit <= 5)")),
        ("renamed_ns", base.replace("legacy", "mason")),
    ];
    let mut keys = Vec::new();
    for (label, src) in &variants {
        let collected = Mutex::new(Vec::<Box<[u8]>>::new());
        parse(src, true, |fe| {
            let take_tmpl = find_templates(fe.ast, "take")[0];
            collected
                .lock()
                .unwrap()
                .push(decl_identity_key(fe.ast, fe.sm, take_tmpl, None).unwrap());
        });
        let pair = collected.into_inner().unwrap();
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0], pair[1], "{label}: compat 19 and 22 must agree");
        keys.push((label, pair[0].clone()));
    }
    let unique: BTreeSet<&[u8]> = keys.iter().map(|(_, k)| k.as_ref()).collect();
    assert_eq!(unique.len(), keys.len(), "every constraint variant must yield a distinct key");

    // Verify NamespaceRename and DeclIdentityMove (moving namespace `legacy`,
    // moving `legacy::limit` alone, and moving unrelated `legacy::Other`).
    let post = base.replace("legacy", "mason");
    assert_clang_oracle(&post, &["_Z4takeIiQgtL_ZN5masonL5limitEELi5EEiT_"]);
    let post_keys = Mutex::new(None::<(Box<[u8]>, Box<[u8]>)>);
    parse(&post, true, |fe| {
        let take_tmpl = find_templates(fe.ast, "take")[0];
        let tu = linkage_names(fe, None);
        let pair = (
            decl_identity_key(fe.ast, fe.sm, take_tmpl, None).unwrap(),
            key(&tu, "take").to_vec().into_boxed_slice(),
        );
        let mut slot = post_keys.lock().unwrap();
        assert_eq!(*slot.get_or_insert_with(|| pair.clone()), pair);
    });
    let (post_tmpl_key, post_spec_key) = post_keys.into_inner().unwrap().unwrap();

    parse(base, true, |fe| {
        let ast = fe.ast;
        let legacy = find_local(ast, ast.tu, "legacy");
        let limit = find_local(ast, legacy, "limit");
        let other = find_local(ast, legacy, "Other");
        let take_tmpl = find_templates(ast, "take")[0];
        let orig_tmpl_key = decl_identity_key(ast, fe.sm, take_tmpl, None).unwrap();
        let orig_tu = attributed_linkage_names(fe, None);
        let orig_spec_key = key(&orig_tu, "take");

        // 1. NamespaceRename projects both template and specialization keys.
        assert_eq!(decl_identity_key(ast, fe.sm, take_tmpl, Some(MOVE)).unwrap(), post_tmpl_key);
        let renamed_tu = attributed_linkage_names(fe, Some(MOVE));
        assert!(renamed_tu.undetermined().is_empty());
        assert_eq!(key(&renamed_tu, "take"), post_spec_key.as_ref());

        // 2. Selective move of namespace `legacy` and of `legacy::limit` alone both project.
        for selection in [&[legacy][..], &[limit][..]] {
            let plan = DeclIdentityMove::new(ast, fe.sm, MOVE, selection, &[]).unwrap();
            assert_eq!(plan.declaration_key(take_tmpl).unwrap(), post_tmpl_key);
            let moved_tu = attributed_linkage_names_after_move(fe, &plan);
            assert!(moved_tu.undetermined().is_empty());
            assert_eq!(key(&moved_tu, "take"), post_spec_key.as_ref());
        }

        // 3. Selective move of unrelated `legacy::Other` keeps `take` unchanged.
        let stay_plan = DeclIdentityMove::new(ast, fe.sm, MOVE, &[other], &[]).unwrap();
        assert_eq!(stay_plan.declaration_key(take_tmpl).unwrap(), orig_tmpl_key);
        let stay_tu = attributed_linkage_names_after_move(fe, &stay_plan);
        assert!(stay_tu.undetermined().is_empty());
        assert_eq!(key(&stay_tu, "take"), orig_spec_key);
    });
}

/// Builtin type traits in `requires`-clauses (`__is_same`, `__is_base_of`;
/// `[meta.unary]`, `[meta.rel]`, `[temp.over.link]`) distinguish trait kinds
/// and operands, project namespace moves, and match `clang++-19` and
/// `clang++-22`.
#[test]
fn type_trait_constraints_distinguish_operands_and_project_moves() {
    let trait_src = "\
namespace legacy { struct Tag {}; }
template <class T> requires __is_same(T, legacy::Tag) int take(T) { return 1; }
int use() { return take(legacy::Tag{}); }
";
    let trait_sym = "_Z4takeIN6legacy3TagEQu9__is_sameT_S1_EEiS2_";
    assert_clang_oracle(trait_src, &[trait_sym]);
    let trait_other_type = trait_src
        .replace("__is_same(T, legacy::Tag)", "__is_same(T, int)")
        .replace("take(legacy::Tag{})", "take(1)");
    let trait_other_kind = trait_src.replace("__is_same", "__is_base_of");
    let trait_post = trait_src.replace("legacy", "mason");

    let trait_keys = Mutex::new(Vec::<(Box<[u8]>, Box<[u8]>)>::new());
    parse(trait_src, true, |fe| {
        let take_tmpl = find_templates(fe.ast, "take")[0];
        let tu = attributed_linkage_names(fe, None);
        assert!(tu.undetermined().is_empty());
        assert_eq!(first(&tu, "take").name.as_ref(), trait_sym);
        trait_keys.lock().unwrap().push((
            decl_identity_key(fe.ast, fe.sm, take_tmpl, None).unwrap(),
            decl_identity_key(fe.ast, fe.sm, take_tmpl, Some(MOVE)).unwrap(),
        ));
    });
    let (base_trait_key, projected_trait_key) = trait_keys.into_inner().unwrap().pop().unwrap();
    for alt in [&trait_other_type, &trait_other_kind] {
        parse(alt, true, |fe| {
            let take_tmpl = find_templates(fe.ast, "take")[0];
            assert_ne!(decl_identity_key(fe.ast, fe.sm, take_tmpl, None).unwrap(), base_trait_key);
        });
    }
    parse(&trait_post, true, |fe| {
        let take_tmpl = find_templates(fe.ast, "take")[0];
        assert_eq!(decl_identity_key(fe.ast, fe.sm, take_tmpl, None).unwrap(), projected_trait_key);
    });
}

/// Equivalent redeclarations (whitespace/comments, template parameter rename,
/// `using namespace`, `using legacy::limit`, forward decl + definition;
/// `[temp.over.link]/6-7`, `[basic.link]/3.2`) share identical identity keys
/// and agree with clang-19/22 mangling.
#[test]
fn equivalent_constrained_redeclarations_share_identical_keys() {
    let expected_sym = "_Z4takeIiQgtL_ZN6legacyL5limitEELi5EEiT_";
    let sources = [
        "\
namespace legacy { constexpr int limit = 10; }
template <class T> requires (legacy::limit > 5) int take(T) { return 1; }
int use() { return take(1); }
",
        "\
namespace legacy { constexpr int limit = 10; }
/* comment */ template <  class   U  >
requires ( /* inner */ legacy::limit  >  5 )
int take(U x) { return x; }
int use() { return take(1); }
",
        "\
namespace legacy { constexpr int limit = 10; }
using namespace legacy;
template <class T> requires (limit > 5) int take(T) { return 1; }
int use() { return take(1); }
",
        "\
namespace legacy { constexpr int limit = 10; }
using legacy::limit;
template <class U> requires (limit > 5) int take(U) { return 1; }
int use() { return take(1); }
",
        "\
namespace legacy { constexpr int limit = 10; }
template <class T> requires (legacy::limit > 5) int take(T);
using namespace legacy;
template <class U> requires (limit > 5) int take(U) { return 1; }
int use() { return take(1); }
",
    ];
    for src in &sources {
        assert_clang_oracle(src, &[expected_sym]);
    }
    let baseline = Mutex::new(None::<(Box<[u8]>, Box<[u8]>)>);
    for src in &sources {
        parse(src, true, |fe| {
            let take_tmpls = find_templates(fe.ast, "take");
            assert_eq!(take_tmpls.len(), 1, "redeclarations must merge into one template");
            let tmpl_key = decl_identity_key(fe.ast, fe.sm, take_tmpls[0], None).unwrap();
            let tu = attributed_linkage_names(fe, None);
            assert!(tu.undetermined().is_empty());
            assert_eq!(first(&tu, "take").name.as_ref(), expected_sym);
            let spec_key = key(&tu, "take").to_vec().into_boxed_slice();
            let mut slot = baseline.lock().unwrap();
            assert_eq!(
                *slot.get_or_insert_with(|| (tmpl_key.clone(), spec_key.clone())),
                (tmpl_key, spec_key)
            );
        });
    }
}

/// Template-head `requires`-clauses, trailing `requires`-clauses, both
/// together, unconstrained overloads, and non-template member functions with
/// trailing `requires`-clauses stay mutually distinct and match clang-19/22
/// (`[temp.constr.decl]`, `[temp.over.link]/6-7`).
#[test]
fn head_requires_trailing_requires_and_member_constraints_stay_distinct_and_match_clang() {
    let separate = "\
namespace legacy { constexpr int limit = 10; }
template <class T> requires (legacy::limit > 5) int take_head(T) { return 1; }
template <class T> int take_trail(T) requires (legacy::limit > 5) { return 2; }
template <class T> requires (legacy::limit > 5) int take_both(T) requires (legacy::limit > 4) { return 3; }
template <class T> int take_plain(T) { return 4; }
template <class T> struct Box {
  int take() requires (legacy::limit > 5) { return 5; }
};
int use() {
  Box<int> b;
  return take_head(1) + take_trail(1) + take_both(1) + take_plain(1) + b.take();
}
";
    let expected = [
        ("take_head", "_Z9take_headIiQgtL_ZN6legacyL5limitEELi5EEiT_"),
        ("take_trail", "_Z10take_trailIiEiT_QgtL_ZN6legacyL5limitEELi5E"),
        ("take_both", "_Z9take_bothIiQgtL_ZN6legacyL5limitEELi5EEiT_QgtL_ZNS0_L5limitEELi4E"),
        ("take_plain", "_Z10take_plainIiEiT_"),
        ("Box<int>::take", "_ZN3BoxIiE4takeEvQgtL_ZN6legacyL5limitEELi5E"),
    ];
    let syms: Vec<&str> = expected.iter().map(|&(_, s)| s).collect();
    assert_clang_oracle(separate, &syms);

    parse(separate, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        assert!(tu.undetermined().is_empty(), "{:?}", tu.undetermined());
        for &(name, sym) in &expected {
            assert_eq!(first(&tu, name).name.as_ref(), sym, "{name}");
        }
    });

    // Same template name overloaded by head requires, trailing requires, both,
    // and unconstrained: all four must obtain distinct keys.
    let overloaded = "\
namespace legacy { constexpr int limit = 10; }
template <class T> int take(T);
template <class T> requires (legacy::limit > 5) int take(T);
template <class T> int take(T) requires (legacy::limit > 5);
template <class T> requires (legacy::limit > 5) int take(T) requires (legacy::limit > 4);
";
    parse(overloaded, true, |fe| {
        let tmpls = find_templates(fe.ast, "take");
        assert_eq!(tmpls.len(), 4);
        let keys: BTreeSet<_> = tmpls
            .iter()
            .map(|&d| decl_identity_key(fe.ast, fe.sm, d, None).expect("key for overload"))
            .collect();
        assert_eq!(keys.len(), 4, "head/trailing/both/unconstrained overloads must stay distinct");
    });

    // Non-template member function with trailing requires projects cleanly across namespace rename.
    let member_pre = "\
namespace legacy { constexpr int limit = 10; }
template <class T> struct Box {
  int take() requires (legacy::limit > 5) { return 1; }
};
int use() { Box<int> b; return b.take(); }
";
    let member_post = member_pre.replace("legacy", "mason");
    let projected = Mutex::new(Vec::<Box<[u8]>>::new());
    parse(member_pre, true, |fe| {
        let tu = attributed_linkage_names(fe, Some(MOVE));
        assert!(tu.undetermined().is_empty());
        projected.lock().unwrap().push(key(&tu, "Box<int>::take").to_vec().into_boxed_slice());
    });
    let saved = projected.into_inner().unwrap();
    parse(&member_post, true, |fe| {
        let tu = linkage_names(fe, None);
        assert_eq!(
            first(&tu, "Box<int>::take").name.as_ref(),
            "_ZN3BoxIiE4takeEvQgtL_ZN5masonL5limitEELi5E"
        );
        assert!(saved.iter().all(|k| k.as_ref() == key(&tu, "Box<int>::take")));
    });
}

/// Type-constraints (`template <ns::C T>`, `template <ns::D<int> T>`, packs;
/// `[temp.param]`, `[temp.constr.decl]`, `[temp.over.link]`), renamed
/// namespaces, `using namespace`, and combinations of all three constraint
/// forms stay distinct/stable and match `clang++-19` and `clang++-22`.
#[test]
fn type_constraints_and_combined_constraints_stay_distinct_and_match_clang() {
    let src = "\
namespace legacy {
  template <class T> concept C = true;
  template <class T, class U> concept D = true;
  constexpr int limit = 10;
}
namespace other {
  template <class T> concept C = true;
}
template <legacy::C T> int f_tc(T) { return 1; }
template <legacy::D<int> T> int f_tc_arg(T) { return 2; }
template <legacy::C... Ts> int f_tc_pack(Ts...) { return 3; }
template <class T> requires legacy::C<T> int f_req_c(T) { return 4; }
template <legacy::C T> requires (legacy::limit > 5) int f_all(T) requires (sizeof(T) > 0) { return 5; }
int use() {
  return f_tc(1) + f_tc_arg(1) + f_tc_pack(1, 2) + f_req_c(1) + f_all(1);
}
";
    let expected = [
        ("f_tc", "_Z4f_tcITkN6legacy1CEiEiT_"),
        ("f_tc_arg", "_Z8f_tc_argITkN6legacy1DIiEEiEiT_"),
        ("f_tc_pack", "_Z9f_tc_packITpTkN6legacy1CEJiiEEiDpT_"),
        ("f_req_c", "_Z7f_req_cIiQsr6legacyE1CIT_EEiS0_"),
        ("f_all", "_Z5f_allITkN6legacy1CEiQgtL_ZNS0_L5limitEELi5EEiT_QgtstS1_Li0E"),
    ];
    let syms: Vec<&str> = expected.iter().map(|&(_, s)| s).collect();
    assert_clang_oracle(src, &syms);

    let post = src.replace("legacy", "mason");
    let projected_all = Mutex::new(Vec::<Box<[u8]>>::new());
    parse(src, true, |fe| {
        let tu = attributed_linkage_names(fe, None);
        assert!(tu.undetermined().is_empty(), "{:?}", tu.undetermined());
        for &(name, sym) in &expected {
            assert_eq!(first(&tu, name).name.as_ref(), sym, "{name}");
        }
        let renamed = attributed_linkage_names(fe, Some(MOVE));
        assert!(renamed.undetermined().is_empty());
        projected_all.lock().unwrap().push(key(&renamed, "f_all").to_vec().into_boxed_slice());
    });
    let saved_all = projected_all.into_inner().unwrap();
    parse(&post, true, |fe| {
        let tu = linkage_names(fe, None);
        assert!(saved_all.iter().all(|k| k.as_ref() == key(&tu, "f_all")));
    });

    // Distinctness across type-constraint vs requires-clause vs renamed concept
    // namespace vs extra concept argument vs subset of combined constraints.
    let forms = "\
namespace legacy {
  template <class T> concept C = true;
  template <class T, class U> concept D = true;
  constexpr int limit = 10;
}
namespace other {
  template <class T> concept C = true;
}
template <legacy::C T> int take(T);
template <other::C T> int take(T);
template <legacy::D<int> T> int take(T);
template <legacy::D<long> T> int take(T);
template <class T> requires legacy::C<T> int take(T);
template <legacy::C T> requires (legacy::limit > 5) int take(T);
template <legacy::C T> int take(T) requires (sizeof(T) > 0);
template <legacy::C T> requires (legacy::limit > 5) int take(T) requires (sizeof(T) > 0);
";
    parse(forms, true, |fe| {
        let tmpls = find_templates(fe.ast, "take");
        assert_eq!(tmpls.len(), 8);
        let keys: BTreeSet<_> = tmpls
            .iter()
            .map(|&d| decl_identity_key(fe.ast, fe.sm, d, None).expect("key for constrained form"))
            .collect();
        assert_eq!(keys.len(), 8, "all 8 constrained forms must have distinct keys");
    });

    // `using namespace legacy; template <C T>` matches `template <legacy::C T>`.
    let tc_qual = "\
namespace legacy { template <class T> concept C = true; }
template <legacy::C T> int take(T) { return 1; }
";
    let tc_using = "\
namespace legacy { template <class T> concept C = true; }
using namespace legacy;
template <C T> int take(T) { return 1; }
";
    let tc_key = Mutex::new(None::<Box<[u8]>>);
    for s in [tc_qual, tc_using] {
        parse(s, true, |fe| {
            let tmpl = find_templates(fe.ast, "take")[0];
            let k = decl_identity_key(fe.ast, fe.sm, tmpl, None).unwrap();
            let mut slot = tc_key.lock().unwrap();
            assert_eq!(*slot.get_or_insert_with(|| k.clone()), k);
        });
    }
}

/// Internal declarations outside the named-namespace/global non-volatile
/// `const` variable rule (`static int`, `[[clang::internal_linkage]] int`,
/// `static const volatile int`, `static` functions, unnamed namespaces;
/// `[basic.link]/3.1`, `[basic.link]/4`, `[basic.link]/15`), pointer-NTTP
/// template-ids inside constraints, and unencoded expression kinds (`typeid`,
/// `offsetof`; `[temp.over.link]`) must fail closed (`None` /
/// `LinkageUnknown::Identity` or `LinkageUnknown::Mangling`,
/// `DependencyBound::Uncertified`).
#[test]
fn unencodable_and_explicitly_internal_constraints_fail_closed() {
    let fail_cases = [
        (
            "unnamed_ns_const",
            "\
namespace legacy { namespace { constexpr int limit = 10; } }
template <class T> requires (legacy::limit > 5) int take(T) { return 1; }
int use() { return take(1); }
",
            LinkageUnknown::Identity,
        ),
        (
            "static_non_const_var",
            "\
namespace legacy { static int limit = 10; }
template <class T> requires (sizeof(legacy::limit) > 0) int take(T) { return 1; }
int use() { return take(1); }
",
            LinkageUnknown::Identity,
        ),
        (
            "internal_linkage_non_const_var",
            "\
namespace legacy { [[clang::internal_linkage]] int limit = 10; }
template <class T> requires (sizeof(legacy::limit) > 0) int take(T) { return 1; }
int use() { return take(1); }
",
            LinkageUnknown::Identity,
        ),
        (
            "static_const_volatile_var",
            "\
namespace legacy { static const volatile int limit = 10; }
template <class T> requires (sizeof(legacy::limit) > 0) int take(T) { return 1; }
int use() { return take(1); }
",
            LinkageUnknown::Identity,
        ),
        (
            "static_constexpr_fn",
            "\
namespace legacy { static constexpr bool ok() { return true; } }
template <class T> requires (legacy::ok()) int take(T) { return 1; }
int use() { return take(1); }
",
            LinkageUnknown::Identity,
        ),
        (
            "pointer_nttp_in_constraint",
            "\
namespace legacy { constexpr int limit = 10; }
template <class T, const int* P> struct Box { static constexpr int v() { return *P; } };
template <class T> requires (Box<T, &legacy::limit>::v() > 0) int take(T) { return 1; }
int use() { return take(1); }
",
            LinkageUnknown::Identity,
        ),
        (
            "unsupported_expr_typeid",
            "\
namespace std { class type_info {}; }
template <class T> requires (sizeof(typeid(T)) > 0) int take(T) { return 1; }
int use() { return take(1); }
",
            LinkageUnknown::Identity,
        ),
        (
            "unsupported_expr_offsetof",
            "\
struct S { int x; };
template <class T> requires (__builtin_offsetof(S, x) == 0) int take(T) { return 1; }
int use() { return take(1); }
",
            LinkageUnknown::Mangling,
        ),
    ];

    for (label, src, expected_err) in fail_cases {
        parse(src, true, |fe| {
            let tmpl = find_templates(fe.ast, "take")[0];
            assert!(
                decl_identity_key(fe.ast, fe.sm, tmpl, None).is_none(),
                "{label}: template must fail closed"
            );
            let tu = attributed_linkage_names(fe, None);
            let take_ent = row(&tu, "take");
            assert!(take_ent.key.is_none(), "{label}: instantiation key must be None");
            assert_eq!(
                take_ent.symbols,
                Err(expected_err),
                "{label}: must report LinkageUnknown::{expected_err:?}"
            );
            let idx = tu.entities.iter().position(|e| e.decl == take_ent.decl).unwrap();
            let u = tu
                .undetermined()
                .iter()
                .find(|u| u.entity == idx)
                .unwrap_or_else(|| panic!("{label}: expected undetermined row"));
            assert_eq!(u.cause, AttributionUnknown::SymbolSet(expected_err));
            assert_eq!(u.original_keys, DependencyBound::Uncertified);
        });
    }
}

/// Pointer NTTP referencing a namespace-scope `constexpr` variable has a
/// TU-private address / internal specialization linkage (`[basic.link]/15`,
/// `[temp.arg.nontype]`) and stays unkeyable.
#[test]
fn pointer_nttp_to_namespace_const_var_stays_unkeyable() {
    let ptr_nttp_src = "\
namespace legacy { constexpr int limit = 10; }
template <const int* P> struct PtrBox { int get() { return *P; } };
int use() { PtrBox<&legacy::limit> b; return b.get(); }
";
    parse(ptr_nttp_src, true, |fe| {
        let ast = fe.ast;
        let ptr_box = find_local(ast, ast.tu, "PtrBox");
        let specs: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| ast.spec_info(d).is_some_and(|(_, s)| ast.first(s.template) == ptr_box))
            .collect();
        assert!(!specs.is_empty());
        for spec in specs {
            assert!(
                decl_identity_key(ast, fe.sm, spec, None).is_none(),
                "pointer NTTP to internal const var must stay unkeyable"
            );
        }
    });
}
