//! Exact-site using-directive opening evidence for source and module inputs.

mod scratch;

use std::path::Path;
use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    NamespaceOpening, UsingDirectiveOpeningError as Error, UsingDirectiveOpeningIndex,
    UsingDirectiveOpenings,
};

use scratch::scratch;

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

fn write(dir: &Path, file: &str, source: &str) {
    std::fs::write(dir.join(file), source).unwrap();
}

fn compile(
    dir: &Path,
    compat: u8,
    args: &[&str],
    errors: u32,
    check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.working_directory = Some(dir.to_path_buf());
    let args = common_args(compat)
        .into_iter()
        .chain(args.iter().map(ToString::to_string))
        .collect::<Vec<_>>();
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, errors, "{args:?}: {:?}", report.first_error);
    assert!(report.value.is_some(), "no frontend for {args:?}");
}

fn common_args(compat: u8) -> [String; 3] {
    ["-std=c++20".to_owned(), TARGET.to_owned(), format!("-fclang-compat={compat}")]
}

fn commands(dir: &Path, compat: u8, args: &[&str]) -> String {
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let output =
        Command::new(kiln).args(common_args(compat)).args(args).current_dir(dir).output().unwrap();
    let report = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{args:?}: {report}");
    report
}

fn queries(fe: &FrontEnd<'_, '_>) -> Vec<Result<UsingDirectiveOpenings, Error>> {
    let index = UsingDirectiveOpeningIndex::new(fe.ast, fe.sm, fe.pp.record().unwrap());
    fe.ast
        .written_refs
        .iter()
        .filter(|(_, row)| row.role == RefRole::UsingDirective)
        .map(|(id, _)| index.query(id))
        .collect()
}

fn line(fe: &FrontEnd<'_, '_>, opening: &NamespaceOpening) -> u32 {
    fe.sm.line_col(opening.definition.namespace_kw).unwrap().line
}

fn file<'a>(fe: &'a FrontEnd<'_, '_>, opening: &NamespaceOpening) -> &'a str {
    fe.sm.file_name(fe.sm.offset_of(opening.definition.namespace_kw).unwrap().0)
}

#[test]
fn textual_headers_count_only_the_openings_in_this_tu_before_the_directive() {
    let dir = scratch("using-openings-headers");
    write(&dir, "shared.h", "namespace legacy { constexpr int task() { return 7; } }\n");
    write(&dir, "other.cpp", "namespace legacy::other { constexpr int stays() { return 13; } }\n");
    let source = "#include \"shared.h\"\nusing namespace legacy;\n\
        #include \"other.cpp\"\nstatic_assert(task() == 7);\n";
    write(&dir, "use.cpp", source);
    write(&dir, "separate.cpp", source.replace("#include \"other.cpp\"\n", "").as_str());
    for compat in [19, 22] {
        compile(&dir, compat, &["-fsyntax-only", "other.cpp"], 0, |fe| {
            assert_eq!(fe.ast.namespace_defs().count(), 2);
        });
        for (file_name, defs) in [("use.cpp", 3), ("separate.cpp", 1)] {
            compile(&dir, compat, &["-fsyntax-only", file_name], 0, move |fe| {
                assert_eq!(fe.ast.namespace_defs().count(), defs);
                let answer = queries(fe).pop().unwrap().unwrap();
                assert!(answer.qualifier.is_empty());
                let [opening] = answer.nominated.openings.as_slice() else {
                    panic!("{answer:?}");
                };
                assert!(file(fe, opening).ends_with("shared.h"), "{}", file(fe, opening));
                assert_eq!(line(fe, opening), 1);
                assert_eq!(fe.ast.first(opening.definition.decl), answer.nominated.namespace);
                let extent = fe.sm.span_text(opening.extent.full).unwrap();
                assert!(extent.starts_with("namespace legacy {"), "{extent}");
            });
        }
    }
}

#[test]
fn forced_header_and_main_file_use_preamble_order_in_both_directions() {
    let dir = scratch("using-openings-forced-include");
    write(&dir, "forced.h", "namespace legacy {}\nusing namespace legacy;\n");
    write(&dir, "live.cpp", "namespace legacy {}\nusing namespace legacy;\n");
    for compat in [19, 22] {
        compile(&dir, compat, &["-include", "forced.h", "-fsyntax-only", "live.cpp"], 0, |fe| {
            let answers = queries(fe);
            let [Ok(prefix), Ok(main)] = answers.as_slice() else { panic!("{answers:?}") };
            let [header] = prefix.nominated.openings.as_slice() else { panic!("{prefix:?}") };
            assert!(file(fe, header).ends_with("forced.h"));
            assert_eq!(main.nominated.openings.len(), 2);
            assert!(main.nominated.openings.iter().any(|d| file(fe, d).ends_with("live.cpp")));
        });
    }
}

#[test]
fn nested_namespace_openings_keep_written_component_order_and_aliases() {
    let dir = scratch("using-openings-nested");
    write(
        &dir,
        "use.cpp",
        "namespace legacy::Parent::Child { constexpr int mover() { return 7; } }\n\
         namespace A = legacy;\n\
         namespace C = A::Parent::Child;\n\
         using namespace ::A::Parent;\n\
         using namespace ::A::Parent::Child;\n\
         using namespace C;\n\
         static_assert(mover() == 7);\n",
    );
    for compat in [19, 22] {
        compile(&dir, compat, &["-fsyntax-only", "use.cpp"], 0, |fe| {
            let answers = queries(fe);
            let [Ok(parent), Ok(child), Ok(alias)] = answers.as_slice() else {
                panic!("{answers:?}")
            };
            assert_eq!(parent.nominated.namespace, child.qualifier[1].namespace);
            assert_eq!(parent.nominated.openings, child.qualifier[1].openings);
            assert_eq!(alias.nominated.namespace, child.nominated.namespace);
            assert_eq!(alias.nominated.openings, child.nominated.openings);
            assert_eq!(fe.ast.decls.get(alias.nominated.written).kind(), DeclKind::NamespaceAlias);
            assert!(child.global_colon.is_some());
            let parts = child.qualifier.iter().chain(std::iter::once(&child.nominated));
            let first_decl = child.qualifier[0].openings[0].definition.decl;
            for (index, (part, spelling)) in parts.zip(["A", "Parent", "Child"]).enumerate() {
                assert_eq!(
                    fe.sm.span_text(fe.ast.written_refs.get(part.reference).range),
                    Some(spelling)
                );
                let [opening] = part.openings.as_slice() else { panic!("{part:?}") };
                assert_eq!(opening.definition.component_index as usize, index);
                assert_eq!(opening.definition.component_count, 3);
                assert_eq!(opening.definition.first_decl, first_decl);
            }
            assert_eq!(
                fe.ast.decls.get(child.qualifier[0].written).kind(),
                DeclKind::NamespaceAlias
            );
        });
    }

    write(
        &dir,
        "moved.cpp",
        "namespace Destination::Child { constexpr int mover() { return 7; } }\n\
         using namespace legacy::Parent;\n",
    );
    for compat in [19, 22] {
        compile(&dir, compat, &["-fsyntax-only", "moved.cpp"], 1, |fe| {
            assert!(
                !fe.ast.namespace_defs().any(|d| {
                    d.name.is_some_and(|span| fe.sm.span_text(span) == Some("Parent"))
                })
            );
        });
    }
}

#[test]
fn current_and_later_openings_inline_resolution_and_named_refusals() {
    let dir = scratch("using-openings-spelling");
    write(
        &dir,
        "use.cpp",
        "namespace legacy { inline namespace I { namespace work {} }\n\
           using namespace legacy::work;\n\
         }\n\
         using namespace legacy;\n\
         namespace legacy {}\n\
         #define NAME legacy\n\
         using namespace NAME;\n\
         using namespace NAME::work;\n\
         void f() { using namespace legacy; }\n\
         #define NS macro_namespace\n\
         namespace NS {}\n\
         using namespace macro_namespace;\n",
    );
    write(
        &dir,
        "ambiguous.cpp",
        "namespace legacy { namespace work {} }\n\
         namespace legacy { inline namespace I { namespace work {} } }\n\
         using namespace legacy::work;\n",
    );
    for compat in [19, 22] {
        compile(&dir, compat, &["-fsyntax-only", "use.cpp"], 0, |fe| {
            let answers = queries(fe);
            let [Ok(inline), Ok(before), Err(name), Err(qual), Err(local), Err(opening)] =
                answers.as_slice()
            else {
                panic!("{answers:?}")
            };
            assert_eq!(inline.qualifier.len(), 1, "the inline namespace was unwritten");
            assert_eq!(line(fe, &inline.qualifier[0].openings[0]), 1);
            assert_ne!(
                inline.nominated.openings[0].definition.parent,
                inline.qualifier[0].namespace
            );
            assert_eq!(before.nominated.openings.len(), 1);
            assert_eq!(*name, Error::MacroSpelling);
            assert_eq!(*qual, Error::MacroSpelling);
            assert!(matches!(local, Error::LocalDirective(_)), "{local:?}");
            assert!(matches!(opening, Error::MacroOpening(_)), "{opening:?}");
        });
        compile(&dir, compat, &["-fsyntax-only", "ambiguous.cpp"], 1, |fe| {
            let answers = queries(fe);
            assert!(
                matches!(answers.as_slice(), [Err(Error::UnresolvedNamespace(_))]),
                "{answers:?}"
            );
        });
    }
}

#[test]
fn module_image_import_order_is_proved_at_each_directive() {
    let dir = scratch("using-openings-module");
    write(
        &dir,
        "m.cppm",
        "export module openings;\nexport namespace legacy { constexpr int task() { return 7; } }\n",
    );
    write(
        &dir,
        "use.cpp",
        "import openings;\n\
         using namespace legacy;\n\
         namespace legacy {}\n\
         using namespace legacy;\n\
         static_assert(task() == 7);\n",
    );
    for compat in [19, 22] {
        let report = commands(
            &dir,
            compat,
            &[
                "-v",
                "-fkiln-bmi-image",
                "-fkiln-decl-extents",
                "-fkiln-written-refs",
                "--precompile",
                "m.cppm",
                "-o",
                "m.pcm",
            ],
        );
        assert!(report.contains("with a declaration image of "), "{report}");
        for native in [true, false] {
            let flag = if native { "-fkiln-bmi-image" } else { "-fno-kiln-bmi-image" };
            compile(
                &dir,
                compat,
                &[flag, "-fmodule-file=openings=m.pcm", "-fsyntax-only", "use.cpp"],
                0,
                move |fe| {
                    let pp = fe.pp.record().unwrap();
                    assert_eq!(!pp.images().is_empty(), native);
                    let answers = queries(fe);
                    if native {
                        let [Ok(before), Ok(after)] = answers.as_slice() else {
                            panic!("{answers:?}")
                        };
                        assert_eq!(before.nominated.openings.len(), 1);
                        assert_eq!(after.nominated.openings.len(), 2);
                        assert!(file(fe, &before.nominated.openings[0]).ends_with("m.cppm"));
                        assert!(
                            after
                                .nominated
                                .openings
                                .iter()
                                .any(|d| file(fe, d).ends_with("use.cpp"))
                        );
                    } else {
                        assert!(
                            answers.iter().all(|r| matches!(r, Err(Error::UnprovenVisibility(_)))),
                            "{answers:?}"
                        );
                    }
                },
            );
        }
    }
}

#[test]
fn module_import_timing_alone_cannot_prove_unexported_openings_reachable() {
    let dir = scratch("using-openings-hidden-module");
    write(&dir, "use.cpp", "import openings;\nusing namespace legacy;\n");
    for compat in [19, 22] {
        for (fragment, native) in [("", true), ("module :private;\n", false)] {
            let source = format!(
                "export module openings;\nexport namespace legacy {{}}\n{fragment}namespace legacy {{ int hidden; }}\n"
            );
            write(&dir, "hidden.cppm", &source);
            let report = commands(
                &dir,
                compat,
                &[
                    "-v",
                    "-fkiln-bmi-image",
                    "-fkiln-decl-extents",
                    "-fkiln-written-refs",
                    "--precompile",
                    "hidden.cppm",
                    "-o",
                    "hidden.pcm",
                ],
            );
            assert_eq!(report.contains("with a declaration image of "), native, "{report}");
            compile(
                &dir,
                compat,
                &[
                    "-fkiln-bmi-image",
                    "-fmodule-file=openings=hidden.pcm",
                    "-fsyntax-only",
                    "use.cpp",
                ],
                0,
                move |fe| {
                    assert_eq!(!fe.pp.record().unwrap().images().is_empty(), native);
                    let answers = queries(fe);
                    let [Err(Error::UnprovenVisibility(decl))] = answers.as_slice() else {
                        panic!("{answers:?}");
                    };
                    if native {
                        assert!(!fe.ast.modules.owner(*decl).exported);
                    }
                },
            );
        }
    }
}
