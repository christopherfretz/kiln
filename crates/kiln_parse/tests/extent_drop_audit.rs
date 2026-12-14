//! Dropped `note_extent_miss` census counters and debug-only row-funnel naming
//! audit (spec/ast.md §18.14.11, WP-5093).

use std::sync::Arc;

use kiln_ast::written_refs::{ExtentDropDeclKind, ExtentDropHolder, SubstKind};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, ParsedTu, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse_with(
    src: &str,
    compat: u32,
    verify: bool,
    skip_nns_probe: bool,
) -> (ParsedTu, Vec<String>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions {
        std: Std::Cxx20,
        clang_compat: compat,
        written_refs: true,
        written_ref_keys: true,
        verify_written_refs: verify,
        fault_skip_nns_probe: skip_nns_probe,
        ..ParseOptions::default()
    };
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    let diags = sink.take().into_iter().map(|d| d.message).collect();
    (tu, diags)
}

fn prelude(sz: &str) -> String {
    format!(
        "template <class T, T V> struct IC {{ static constexpr T value = V; }};\n\
         template <class T> struct W {{ W() noexcept(sizeof(T) == sizeof({sz})); }};\n\
         template <bool B, class A, class B2> struct Pick {{ using type = A; }};\n\
         template <class A, class B2> struct Pick<false, A, B2> {{ using type = B2; }};\n\
         struct Meta {{}}; struct Other {{}};\n\
         template <class T> struct TrB {{ using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; }};\n\
         template <class T> struct TrBC {{ using type = typename Pick<__is_same(T, long), Meta, Other>::type; }};\n\
         template <class T> using Ret = decltype(((T *)0)->f());\n\
         template <class T> struct Box {{ T t; using type = T; }};\n"
    )
}

/// Dropped `note_extent_miss` events are counted by holder kind (`none`,
/// `blocked`, `repeat`) and by declaration kind, printed in `dump_census`, and
/// leave key accounts unchanged at both compat 19 and 22.
#[test]
fn extent_drops_counted_by_holder_and_decl_kind_without_changing_accounts() {
    let src = format!(
        "{}\
         template <class T> struct Wrap {{ typename TrB<T>::type field; }};\n\
         static_assert(sizeof(Wrap<int>) > 0);\n\
         void plain_fn() {{ (void)sizeof(Wrap<char>); }}\n\
         template <class T> void tmpl_fn(T) {{ (void)sizeof(Wrap<T>); }}\n\
         void call_tmpl() {{ tmpl_fn(short{{}}); }}\n\
         template <class T> using UseMissed = typename TrB<T>::type;\n\
         template <class T> using UseClean = typename TrBC<T>::type;\n\
         using k_missed = UseMissed<long>;\n\
         using k_clean = UseClean<long>;\n",
        prelude("int")
    );
    for compat in [19, 22] {
        let (tu, diags) = parse_with(&src, compat, true, false);
        assert!(diags.is_empty(), "compat {compat}: unexpected diags {diags:?}");
        let refs = &tu.ast.written_refs;
        let dh = refs.extent_drop_holders();
        let dd = refs.extent_drop_decls();
        let sum_h: u64 = dh.iter().sum();
        let sum_d: u64 = dd.iter().sum();
        assert_eq!(sum_h, sum_d, "compat {compat}: holder sum ({dh:?}) != decl sum ({dd:?})");
        assert!(
            dh[ExtentDropHolder::None as usize] > 0,
            "compat {compat}: expected none drops, got {dh:?}"
        );
        assert!(
            dh[ExtentDropHolder::Blocked as usize] > 0,
            "compat {compat}: expected blocked drops, got {dh:?}"
        );
        assert!(
            dd[ExtentDropDeclKind::Namespace as usize] > 0,
            "compat {compat}: expected namespace-scope drops, got {dd:?}"
        );
        assert!(
            dd[ExtentDropDeclKind::Function as usize] > 0,
            "compat {compat}: expected function drops, got {dd:?}"
        );
        assert_eq!(refs.naming_audit_misses(), 0, "compat {compat}");

        let census = refs.dump_census(&tu.ast);
        assert!(census.contains("census-extent-drops none="), "compat {compat}:\n{census}");
        assert!(census.contains("  by-decl: ns="), "compat {compat}:\n{census}");
        assert!(census.contains("census-naming-audit-misses 0\n"), "compat {compat}:\n{census}");

        // Accounts are unchanged: `UseMissed<long>` is charged and `UseClean<long>` is complete.
        let mut saw_missed = false;
        let mut saw_clean = false;
        for (_, k) in refs.subst_keys() {
            if k.kind != SubstKind::Alias {
                continue;
            }
            let mut name = String::new();
            kiln_ast::types::TypeNames::write_decl_name(&tu.ast, k.template, true, &mut name);
            if name == "UseMissed" {
                saw_missed = true;
                assert!(
                    k.unaccounted().is_some_and(|n| n > 0),
                    "compat {compat}: UseMissed should stay charged"
                );
            } else if name == "UseClean" {
                saw_clean = true;
                assert_eq!(
                    k.unaccounted(),
                    Some(0),
                    "compat {compat}: UseClean should stay complete"
                );
            }
        }
        assert!(saw_missed && saw_clean, "compat {compat}: expected both alias keys");
    }
}

/// Unqualified, qualified, and using-declared NNS typedef uses at compat 19 & 22:
/// clean with the NNS probe intact (`naming_audit_misses == 0`, key charged),
/// and trips the debug-only row-funnel naming audit when the NNS probe is disabled.
#[test]
fn naming_audit_passes_clean_and_trips_nns_typedef_when_probe_removed() {
    let cases = [
        (
            "unqualified_nns_typedef",
            "using GT = Box<TrB<long>::type>;\n\
             struct U { GT::type f() const; };\n\
             using k = Ret<U>;\n",
        ),
        (
            "qualified_nns_typedef",
            "namespace NS { using QGT = Box<TrB<long>::type>; }\n\
             struct U { NS::QGT::type f() const; };\n\
             using k = Ret<U>;\n",
        ),
        (
            "using_decl_nns_typedef",
            "namespace NS { using QGT = Box<TrB<long>::type>; }\n\
             namespace N9 { using NS::QGT; }\n\
             struct U { N9::QGT::type f() const; };\n\
             using k = Ret<U>;\n",
        ),
    ];

    for compat in [19, 22] {
        for sz in ["int", "long"] {
            for (label, body) in cases {
                let src = format!("{}{body}", prelude(sz));

                // Intact NNS probe: charged account, 0 audit misses, 0 verifier diagnostics.
                let (tu, diags) = parse_with(&src, compat, true, false);
                assert!(
                    diags.is_empty(),
                    "{label} compat={compat} SZ={sz} clean: unexpected diags {diags:?}"
                );
                assert_eq!(
                    tu.ast.written_refs.naming_audit_misses(),
                    0,
                    "{label} compat={compat} SZ={sz} clean: audit misses must be 0"
                );
                let census = tu.ast.written_refs.dump_census(&tu.ast);
                assert!(
                    census.contains("census-naming-audit-misses 0\n"),
                    "{label} compat={compat} SZ={sz}:\n{census}"
                );
                let ret_charged = tu.ast.written_refs.subst_keys().any(|(_, k)| {
                    if k.kind != SubstKind::Alias {
                        return false;
                    }
                    let mut name = String::new();
                    kiln_ast::types::TypeNames::write_decl_name(
                        &tu.ast, k.template, true, &mut name,
                    );
                    name == "Ret" && k.unaccounted().is_some_and(|n| n > 0)
                });
                assert!(
                    ret_charged,
                    "{label} compat={compat} SZ={sz}: Ret<U> must be charged when probe is active"
                );

                // Debug builds: with the NNS probe removed via the mutation hook, the
                // row-funnel naming audit must catch the unprobed NNS typedef.
                #[cfg(debug_assertions)]
                {
                    let (fault_tu, fault_diags) = parse_with(&src, compat, true, true);
                    let misses = fault_tu.ast.written_refs.naming_audit_misses();
                    assert!(
                        misses >= 1,
                        "{label} compat={compat} SZ={sz} without NNS probe: expected naming audit miss, got {misses}"
                    );
                    let fault_census = fault_tu.ast.written_refs.dump_census(&fault_tu.ast);
                    assert!(
                        fault_census.contains(&format!("census-naming-audit-misses {misses}\n")),
                        "{label} compat={compat} SZ={sz}:\n{fault_census}"
                    );
                    assert!(
                        fault_diags.iter().any(|m| m.contains("reached row funnel without probe")),
                        "{label} compat={compat} SZ={sz}: expected verify diagnostic, got {fault_diags:?}"
                    );
                }
            }
        }
    }
}

/// Clean controls and non-use roles (redeclarations, `using`-declarators,
/// pointers to missed classes, and `static_assert` inside a class body) must
/// never trip the row-funnel naming audit.
#[test]
fn naming_audit_zero_on_clean_controls_and_excluded_roles() {
    let src = format!(
        "{}\
         struct MissedClass : TrB<long>::type {{}};\n\
         using CleanGT = Box<TrBC<long>::type>;\n\
         namespace NS {{ int missed_fn(TrB<long>::type); }}\n\
         int NS::missed_fn(TrB<long>::type) {{ return 0; }}\n\
         namespace N2 {{ using NS::missed_fn; }}\n\
         struct S {{\n\
             MissedClass *p;\n\
             CleanGT::type f() const;\n\
             static_assert(sizeof(MissedClass) > 0);\n\
         }};\n\
         using k = Ret<S>;\n",
        prelude("int")
    );
    for compat in [19, 22] {
        let (tu, diags) = parse_with(&src, compat, true, false);
        assert!(diags.is_empty(), "compat {compat}: unexpected diags {diags:?}");
        assert_eq!(tu.ast.written_refs.naming_audit_misses(), 0, "compat {compat}");
    }
}
