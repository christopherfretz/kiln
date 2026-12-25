//! V2 of `KILN_VERIFY_ODR_USES` (spec/ast.md §29.6.10): every function
//! or variable the module declares, or defines because it was used, must
//! not answer `NotUsed`. The test-only mutation (`odr-verify-mutation`)
//! drops every record of the entities named `odr_verify_dropped_mark`;
//! V2 must report each one the module refers to.

use std::sync::Arc;

use kiln_abi::{Arch, Target};
use kiln_codegen::{CodegenOptions, emit_with_diags};
use kiln_diag::{DiagEngine, DiagId, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// The V1 messages of the parse and the V2 messages of code generation,
/// for `src` compiled with the check on.
fn faults(src: &str) -> (Vec<String>, Vec<String>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let mut tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        target.clone(),
        &ParseOptions { verify_odr_uses: true, ..ParseOptions::default() },
        ConstexprLimits::default(),
    );
    let (v1, others): (Vec<_>, Vec<_>) = sink
        .take()
        .into_iter()
        .filter(|d| d.level >= Level::Error)
        .partition(|d| d.id == Some(DiagId::drv_verify_odr_uses));
    assert!(others.is_empty(), "parse errors: {others:?}");
    let opts = CodegenOptions {
        source_filename: "t.cpp".to_owned(),
        verify_odr_uses: true,
        ..CodegenOptions::default()
    };
    let (m, diags) = emit_with_diags(&mut tu.ast, &mut tu.oven, &target, &opts);
    m.expect("codegen");
    let v2 = diags
        .into_iter()
        .filter(|d| d.id() == Some(DiagId::drv_verify_odr_uses))
        .map(|d| {
            let m = d.message();
            m.strip_prefix("kiln internal check failed (odr-use records): ")
                .unwrap_or(&m)
                .to_owned()
        })
        .collect();
    (v1.into_iter().map(|d| d.message).collect(), v2)
}

const SRC: &str = "int odr_verify_dropped_mark(int);\n\
                   inline int odr_verify_dropped_mark() { return 1; }\n\
                   namespace n { extern int odr_verify_dropped_mark; }\n\
                   namespace m { inline int odr_verify_dropped_mark = 3; }\n\
                   static int unused_internal() { return 0; }\n\
                   int defined_unused() { return 2; }\n\
                   int caller() {\n\
                   \x20 return odr_verify_dropped_mark(0) + odr_verify_dropped_mark()\n\
                   \x20   + n::odr_verify_dropped_mark + m::odr_verify_dropped_mark;\n\
                   }\n";

#[test]
fn v2_reports_each_dropped_mark_the_module_refers_to() {
    let (v1, v2) = faults(SRC);
    assert_eq!(v1.len(), 4, "V1 reports each entity:\n{}", v1.join("\n"));
    assert_eq!(
        v2,
        [
            "V2: 'odr_verify_dropped_mark' is declared by the module but answers not-used",
            "V2: 'odr_verify_dropped_mark' is defined by the module on use but answers not-used",
            "V2: 'n::odr_verify_dropped_mark' is declared by the module but answers not-used",
            "V2: 'm::odr_verify_dropped_mark' is defined by the module on use but answers not-used",
        ],
    );
}

#[test]
fn v2_is_clean_without_the_mutation() {
    let (v1, v2) = faults(&SRC.replace("odr_verify_dropped_mark", "kept_mark"));
    assert!(v1.is_empty() && v2.is_empty(), "{v1:?} {v2:?}");
}

/// A function that a template redeclares in a block is still defined on
/// use, so its lost mark is a fault (WP-5913): with the answer "no symbol:
/// dependent" for it, V2 passed this program.
#[test]
fn v2_reports_a_dropped_mark_of_a_function_redeclared_in_a_template() {
    for place in [
        "template <class T> int t() { int odr_verify_dropped_mark(); return 0; }",
        "int g() { auto l = [](auto) { int odr_verify_dropped_mark(); return 0; }; return 0; }",
    ] {
        let (_, v2) = faults(&format!(
            "inline int odr_verify_dropped_mark() {{ return 1; }}\n{place}\n\
             int caller() {{ return odr_verify_dropped_mark(); }}\n"
        ));
        assert_eq!(
            v2,
            ["V2: 'odr_verify_dropped_mark' is defined by the module on use but answers not-used"],
            "{place}"
        );
    }
}
