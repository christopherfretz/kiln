//! WP-3872. Querying a finished translation unit preserves its declarations,
//! source buffers and diagnostics, including when a designator cannot bind.

mod scratch;

use kiln_ast::decl::DeclKind;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::{DesignatorError, DesignatorOptions, designator_lookup};

#[test]
fn designator_failures_preserve_finished_unit() {
    let dir = scratch::scratch("designator-state");
    let source = dir.join("input.cpp");
    std::fs::write(
        &source,
        "namespace api {\n\
         template<class T> int f(T) { return 0; }\n\
         template int f<int>(int);\n\
         int g(int);\n\
         int g(int) { return 1; }\n\
         }\n",
    )
    .unwrap();
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        "-fkiln-written-refs".to_owned(),
        source.display().to_string(),
    ];
    let output = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let state = || {
            (
                ast.decls.len(),
                ast.written_refs.len(),
                ast.symbols().len(),
                fe.sm.file_count(),
                fe.diags.error_count(),
                fe.diags.warning_count(),
            )
        };
        let before = state();
        let lookup = |text| designator_lookup(fe, text, DesignatorOptions::default());

        let [definition] = lookup("::api::g(int)").unwrap().try_into().unwrap();
        assert_eq!(ast.first(definition), definition);
        assert_ne!(ast.latest(definition), definition);

        let [specialization] = lookup("api::f<int>(int)").unwrap().try_into().unwrap();
        let template = ast.spec_info(specialization).expect("existing specialization").1.template;
        assert_eq!(ast.decls.get(template).kind(), DeclKind::FunctionTemplate);
        assert!(lookup("api::f").unwrap().contains(&ast.first(template)));
        assert_eq!(lookup("api::f<long>(long)"), Err(DesignatorError::NotFound));
        assert_eq!(lookup("api::g(int) trailing"), Err(DesignatorError::InvalidDesignator));
        assert_eq!(lookup("api::missing_query_symbol"), Err(DesignatorError::NotFound));
        assert_eq!(lookup("::api::g(int)").unwrap(), vec![definition]);
        assert_eq!(state(), before);
    })
    .unwrap();
    assert_eq!((output.errors, output.value), (0, Some(())), "{:?}", output.first_error);
}

#[test]
fn designator_redeclarations_do_not_follow_terminal_using_shadows() {
    let dir = scratch::scratch("designator-using");
    let source = dir.join("input.cpp");
    std::fs::write(
        &source,
        "namespace library {\n\
         long pick(double);\n\
         struct Record { static int member(int); };\n\
         }\n\
         namespace api {\n\
         int pick(int);\n\
         using library::pick;\n\
         using library::Record;\n\
         }\n",
    )
    .unwrap();
    let args = ["-std=c++20".to_owned(), "-fsyntax-only".to_owned(), source.display().to_string()];
    let output = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        let lookup = |text| designator_lookup(fe, text, DesignatorOptions::default());
        let own = lookup("::api::pick(int)").unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!(lookup("api::pick").unwrap(), own);
        assert!(matches!(
            lookup("api::pick(double)"),
            Err(DesignatorError::UsingDeclaration { shadows }) if !shadows.is_empty()
        ));
        let member = lookup("library::Record::member(int)").unwrap();
        assert_eq!(member.len(), 1);
        assert_eq!(lookup("::api::Record::member(int)").unwrap(), member);
    })
    .unwrap();
    assert_eq!((output.errors, output.value), (0, Some(())), "{:?}", output.first_error);
}
