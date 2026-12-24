//! Exact-site using-directive opening evidence for source and module inputs.

mod scratch;
mod toolchain;

use std::path::Path;
use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::exact_map::file_identity_of_path;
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

fn clang_case(dir: &Path, compat: u8, source: &str, rejection: Option<&str>) {
    let clang = format!("clang++-{compat}");
    let executable = Path::new(source).with_extension("run");
    let output = match Command::new(&clang)
        .args(["-std=c++20", source, "-o"])
        .arg(&executable)
        .current_dir(dir)
        .output()
    {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping {clang} for {source}: {error}");
            return;
        }
        Err(error) => panic!("{clang} {source}: {error}"),
    };
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    if let Some(expected) = rejection {
        assert!(
            !output.status.success() && diagnostics.contains(expected),
            "{clang} {source}: {diagnostics}"
        );
    } else {
        assert!(output.status.success(), "{clang} {source}: {diagnostics}");
        assert!(
            Command::new(dir.join(executable)).status().unwrap().success(),
            "{clang} {source}: wrong result"
        );
    }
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
            let identity = file_identity_of_path(&dir.join("shared.h"));
            compile(&dir, compat, &["-fsyntax-only", file_name], 0, move |fe| {
                assert_eq!(fe.ast.namespace_defs().count(), defs);
                let answer = queries(fe).pop().unwrap().unwrap();
                assert!(answer.qualifier.is_empty());
                let [opening] = answer.nominated.openings.as_slice() else {
                    panic!("{answer:?}");
                };
                assert!(file(fe, opening).ends_with("shared.h"), "{}", file(fe, opening));
                assert_eq!(line(fe, opening), 1);
                assert_eq!(opening.source_key(fe.sm), Some((identity, 10..16)));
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
            assert_eq!(alias.aliases.len(), 2);
            assert!(alias.aliases.iter().any(|dep| dep.declaration == alias.nominated.written));
            assert!(alias.aliases.iter().any(|dep| dep.declaration == child.qualifier[0].written));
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
                let (_, name) = opening.source_key(fe.sm).unwrap();
                let actual = opening.definition.name.unwrap();
                assert_eq!(name.start, fe.sm.offset_of(actual.lo).unwrap().1);
                assert_eq!(name.end, fe.sm.offset_of(actual.hi).unwrap().1);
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
fn namespace_alias_depends_on_its_exact_opening_and_earlier_target_openings() {
    let dir = scratch("using-openings-alias-site");
    let source = "namespace real { int value() { return 7; } }\n\
                  namespace outer { int keep; }\n\
                  namespace outer { namespace A = real; }\n\
                  namespace real {}\n\
                  using namespace outer::A;\n\
                  int main() { return value() != 7; }\n";
    let moved = source.replace("namespace outer { namespace A", "namespace moved { namespace A");
    write(&dir, "alias.cpp", source);
    write(&dir, "alias-moved.cpp", &moved);
    write(&dir, "alias-respelled.cpp", &moved.replace("outer::A", "moved::A"));
    let expected_key = u32::try_from(source.find("A =").unwrap()).unwrap();
    for compat in [19, 22] {
        for (file, opening_count) in [("alias.cpp", 2), ("alias-respelled.cpp", 1)] {
            let identity = file_identity_of_path(&dir.join(file));
            compile(&dir, compat, &["-fsyntax-only", file], 0, move |fe| {
                let answer = queries(fe).pop().unwrap().unwrap();
                assert_eq!(answer.qualifier[0].openings.len(), opening_count);
                assert_eq!(answer.nominated.openings.len(), 2);
                let [alias] = answer.aliases.as_slice() else { panic!("{answer:?}") };
                assert_eq!(alias.declaration, answer.nominated.written);
                assert_eq!(fe.sm.span_text(alias.extent.full), Some("namespace A = real;"));
                assert_eq!(alias.source_key, (identity, expected_key..expected_key + 1));
                assert_eq!(line(fe, &alias.containing_opening.unwrap()), 3);
                assert_eq!(alias.containing_opening, answer.qualifier[0].openings.last().copied());
                let [target] = alias.target.openings.as_slice() else { panic!("{alias:?}") };
                assert_eq!(line(fe, target), 1);
            });
            clang_case(&dir, compat, file, None);
        }
        clang_case(
            &dir,
            compat,
            "alias-moved.cpp",
            Some("no namespace named 'A' in namespace 'outer'"),
        );
    }
}

#[test]
fn namespace_alias_redeclarations_are_alternatives_at_the_directive() {
    let dir = scratch("using-openings-alias-redeclarations");
    let variants = [
        ("alias.cpp", ["outer", "outer"], &[3, 4][..]),
        ("move-first.cpp", ["moved", "outer"], &[4][..]),
        ("move-second.cpp", ["outer", "moved"], &[3][..]),
        ("move-both.cpp", ["moved", "moved"], &[][..]),
    ];
    for (file, [first, second], lines) in variants {
        let source = format!(
            "namespace real {{ int value() {{ return 7; }} }}\n\
             namespace outer {{ int keep; }}\n\
             namespace {first} {{ namespace A = real; }}\n\
             namespace {second} {{ namespace A = real; }}\n\
             using namespace outer::A;\n\
             namespace outer {{ namespace A = real; }}\n\
             int main() {{ return value() != 7; }}\n"
        );
        write(&dir, file, &source);
        for compat in [19, 22] {
            if lines.is_empty() {
                clang_case(&dir, compat, file, Some("no namespace named 'A' in namespace 'outer'"));
                continue;
            }
            let identity = file_identity_of_path(&dir.join(file));
            compile(&dir, compat, &["-fsyntax-only", file], 0, |fe| {
                let answer = queries(fe).pop().unwrap().unwrap();
                assert_eq!(answer.aliases.len(), lines.len());
                assert_eq!(answer.nominated.alias_declarations.len(), lines.len());
                assert!(answer.nominated.alias_declarations.contains(&answer.nominated.written));
                let mut dependencies = answer.aliases.iter().collect::<Vec<_>>();
                dependencies.sort_by_key(|dep| line(fe, &dep.containing_opening.unwrap()));
                for (dep, &expected) in dependencies.into_iter().zip(lines) {
                    let opening = dep.containing_opening.unwrap();
                    assert_eq!(line(fe, &opening), expected);
                    assert!(answer.qualifier[0].openings.contains(&opening));
                    assert!(answer.nominated.alias_declarations.contains(&dep.declaration));
                    assert_eq!(fe.sm.span_text(dep.extent.full), Some("namespace A = real;"));
                    let (_, offset) = fe.sm.offset_of(dep.extent.name.lo).unwrap();
                    assert_eq!(dep.source_key.0, identity);
                    assert_eq!(dep.source_key.1, offset..offset + 1);
                }
            });
            clang_case(&dir, compat, file, None);
        }
    }
}

#[test]
fn namespace_alias_chains_keep_redeclarations_at_each_target_site() {
    let dir = scratch("using-openings-alias-repeated-header");
    write(&dir, "alias.h", "namespace outer { namespace A = real; }\n");
    write(
        &dir,
        "chain.cpp",
        "namespace real { int value() { return 7; } }\n\
         #include \"alias.h\"\nnamespace B = outer::A;\n\
         #include \"alias.h\"\nnamespace B = outer::A;\n\
         using namespace B;\n\
         #include \"alias.h\"\nnamespace B = outer::A;\n\
         int main() { return value() != 7; }\n",
    );
    for compat in [19, 22] {
        compile(&dir, compat, &["-fsyntax-only", "chain.cpp"], 0, |fe| {
            let answer = queries(fe).pop().unwrap().unwrap();
            let [b_early, b_late] = answer.nominated.alias_declarations.as_slice() else {
                panic!("{answer:?}");
            };
            let evidence = |id| answer.aliases.iter().find(|dep| dep.declaration == id).unwrap();
            let b_early = evidence(*b_early);
            let b_late = evidence(*b_late);
            let [a_early] = b_early.target.alias_declarations.as_slice() else {
                panic!("{b_early:?}");
            };
            let [also_early, a_late] = b_late.target.alias_declarations.as_slice() else {
                panic!("{b_late:?}");
            };
            assert_eq!(a_early, also_early);
            assert_ne!(a_early, a_late);
            assert_eq!(answer.aliases.len(), 4);
            let a_early = evidence(*a_early);
            let a_late = evidence(*a_late);
            assert_eq!(a_early.source_key, a_late.source_key);
            assert_ne!(a_early.extent, a_late.extent);
            assert_ne!(a_early.containing_opening, a_late.containing_opening);
        });
        clang_case(&dir, compat, "chain.cpp", None);
    }
}

#[test]
fn namespace_alias_redeclarations_are_scoped_to_their_block() {
    let dir = scratch("using-openings-alias-block");
    write(
        &dir,
        "block.cpp",
        "namespace real { int value() { return 7; } }\n\
         int main() {\n\
           { namespace A = real; }\n\
           namespace A = real;\n\
           label: namespace A = real;\n\
           { namespace A = real; using namespace A; }\n\
           using namespace A;\n\
           return value() != 7;\n\
         }\n",
    );
    for compat in [19, 22] {
        compile(&dir, compat, &["-fsyntax-only", "block.cpp"], 0, |fe| {
            let answers = queries(fe);
            let [Ok(inner), Ok(outer)] = answers.as_slice() else { panic!("{answers:?}") };
            let lines = |answer: &UsingDirectiveOpenings| {
                let mut lines = answer
                    .aliases
                    .iter()
                    .map(|dep| fe.sm.line_col(dep.extent.name.lo).unwrap().line)
                    .collect::<Vec<_>>();
                lines.sort_unstable();
                lines
            };
            assert_eq!(lines(inner), [6]);
            assert_eq!(lines(outer), [4, 5]);
        });
        clang_case(&dir, compat, "block.cpp", None);
    }
}

#[test]
fn namespace_alias_target_paths_must_be_written_at_every_hop() {
    let dir = scratch("using-openings-alias-path");
    let source = "namespace x::target { int value() { return 7; } }\n\
                  namespace outer {}\nnamespace outer { using namespace x; }\n\
                  namespace T = outer::target;\nnamespace U = T;\n\
                  using namespace T;\nusing namespace U;\n\
                  int main() { return value() != 7; }\n";
    let moved = source.replace("namespace outer { using", "namespace moved { using");
    write(&dir, "alias-path.cpp", source);
    write(&dir, "alias-path-moved.cpp", &moved);
    write(&dir, "alias-path-respelled.cpp", &moved.replace("outer::target", "::x::target"));
    for compat in [19, 22] {
        compile(&dir, compat, &["-fsyntax-only", "alias-path.cpp"], 0, |fe| {
            let answers = queries(fe);
            let [
                Ok(_),
                Err(Error::UnwrittenLookupPath(direct)),
                Err(Error::UnwrittenLookupPath(chain)),
            ] = answers.as_slice()
            else {
                panic!("{answers:?}")
            };
            assert_eq!(direct, chain);
            let target = fe.ast.written_refs.get(*direct);
            assert_eq!(target.role, RefRole::NamespaceAlias);
            assert_eq!(fe.sm.span_text(target.range), Some("target"));
        });
        compile(&dir, compat, &["-fsyntax-only", "alias-path-respelled.cpp"], 0, |fe| {
            let answers = queries(fe);
            let [Ok(_), Ok(direct), Ok(chain)] = answers.as_slice() else { panic!("{answers:?}") };
            let [t] = direct.aliases.as_slice() else { panic!("{direct:?}") };
            assert_eq!(t.declaration, direct.nominated.written);
            assert!(t.global_colon.is_some());
            assert!(t.containing_opening.is_none());
            let [u, through_t] = chain.aliases.as_slice() else { panic!("{chain:?}") };
            assert_eq!(u.declaration, chain.nominated.written);
            assert_eq!(u.target.written, through_t.declaration);
            assert_eq!(through_t, t);
        });
        clang_case(&dir, compat, "alias-path.cpp", None);
        clang_case(
            &dir,
            compat,
            "alias-path-moved.cpp",
            Some("no namespace named 'target' in namespace 'outer'"),
        );
        clang_case(&dir, compat, "alias-path-respelled.cpp", None);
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
            let [Err(inline), Ok(before), Err(name), Err(qual), Ok(local), Err(opening)] =
                answers.as_slice()
            else {
                panic!("{answers:?}")
            };
            assert!(matches!(inline, Error::UnwrittenLookupPath(_)), "{inline:?}");
            assert_eq!(before.nominated.openings.len(), 1);
            assert_eq!(*name, Error::MacroSpelling);
            assert_eq!(*qual, Error::MacroSpelling);
            assert_eq!(local.nominated.openings.len(), 2);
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
fn unwritten_namespace_lookup_paths_need_their_own_evidence() {
    let dir = scratch("using-openings-unwritten");
    let cases = [
        (
            "qualified",
            "namespace x { namespace target { int value() { return 7; } } }\n\
             namespace outer {}\nnamespace outer { using namespace x; }\n\
             using namespace outer::target;\nint main() { return value() != 7; }\n",
            "namespace outer { using namespace x; }",
            "namespace moved { using namespace x; }",
            "outer::target",
            "x::target",
            "no namespace named 'target' in namespace 'outer'",
        ),
        (
            "unqualified",
            "namespace x { namespace target { int value() { return 7; } } }\n\
             using namespace x;\nusing namespace target;\nint main() { return value() != 7; }\n",
            "using namespace x;",
            "namespace moved { using namespace x; }",
            "target",
            "x::target",
            "no namespace named 'target'",
        ),
        (
            "block-unqualified",
            "namespace x { namespace target { int value() { return 7; } } }\n\
             int main() { using namespace x; using namespace target; return value() != 7; }\n",
            "using namespace x;",
            "{ using namespace x; }",
            "target",
            "x::target",
            "no namespace named 'target'",
        ),
        (
            "inline",
            "namespace outer {}\nnamespace outer { inline namespace v1 { namespace target {\n\
               int value() { return 7; } } } }\n\
             using namespace outer::target;\nint main() { return value() != 7; }\n",
            "namespace outer { inline namespace v1",
            "namespace moved { inline namespace v1",
            "outer::target",
            "moved::v1::target",
            "no namespace named 'target' in namespace 'outer'",
        ),
    ];
    for (label, src, old, new, indirect, direct, diagnostic) in cases {
        let original = format!("{label}.cpp");
        let moved = format!("{label}-moved.cpp");
        let respelled = format!("{label}-respelled.cpp");
        write(&dir, &original, src);
        let relocated = src.replace(old, new);
        write(&dir, &moved, &relocated);
        write(
            &dir,
            &respelled,
            &relocated.replace(
                &format!("using namespace {indirect};"),
                &format!("using namespace {direct};"),
            ),
        );
        for compat in [19, 22] {
            compile(&dir, compat, &["-fsyntax-only", &original], 0, |fe| {
                let answers = queries(fe);
                assert!(answers[..answers.len() - 1].iter().all(Result::is_ok));
                let Err(Error::UnwrittenLookupPath(id)) = answers.last().unwrap() else {
                    panic!("{answers:?}");
                };
                assert_eq!(fe.sm.span_text(fe.ast.written_refs.get(*id).range), Some("target"));
            });
            compile(&dir, compat, &["-fsyntax-only", &respelled], 0, |fe| {
                let answers = queries(fe);
                assert!(answers.iter().all(Result::is_ok), "{answers:?}");
            });
            clang_case(&dir, compat, &original, None);
            clang_case(&dir, compat, &moved, Some(diagnostic));
            clang_case(&dir, compat, &respelled, None);
        }
    }
}

#[test]
fn block_directives_use_semantic_scope_and_original_source_order() {
    let dir = scratch("using-openings-block");
    let src = "namespace outer {\n\
       namespace source { constexpr int value() { return 7; } }\n\
       namespace nested {\n\
         int free() { using namespace source; return value(); }\n\
         struct X { int member() { using namespace source; return value(); } };\n\
         template<class T> int templated(T) { using namespace source; return value(); }\n\
         auto lambda = [](auto) { using namespace source; return value(); };\n\
       }\n\
       int out();\n\
     }\n\
     int outer::out() { namespace Alias = source; using namespace Alias; return value(); }\n\
     namespace outer::source {}\n\
     int main() { using namespace outer::nested;\n\
       return !(free() == 7 && X{}.member() == 7 && templated(0) == 7 && lambda(0) == 7 && outer::out() == 7); }\n";
    write(&dir, "local.cpp", src);
    let moved = src
        .replace("namespace source { constexpr int value() { return 7; } }\n", "")
        .replace("using namespace source", "using namespace ::destination::source")
        .replace("namespace Alias = source", "namespace Alias = ::destination::source");
    write(
        &dir,
        "local-moved.cpp",
        &format!(
            "namespace destination::source {{ constexpr int value() {{ return 7; }} }}\n{moved}"
        ),
    );
    for compat in [19, 22] {
        for (source, opening) in [("local.cpp", 2), ("local-moved.cpp", 1)] {
            compile(&dir, compat, &["-fsyntax-only", source], 0, |fe| {
                let answers = queries(fe);
                assert_eq!(answers.len(), 6, "{answers:?}");
                for answer in &answers[..5] {
                    let answer = answer.as_ref().unwrap();
                    let [found] = answer.nominated.openings.as_slice() else {
                        panic!("{answer:?}");
                    };
                    assert_eq!(line(fe, found), opening);
                }
                assert!(answers[5].is_ok(), "{answers:?}");
            });
            clang_case(&dir, compat, source, None);
        }
    }
}

#[test]
fn macro_attributes_keep_the_spelled_namespace_opening() {
    let dir = scratch("using-openings-macro-attribute");
    let src = "#define API __attribute__((visibility(\"default\")))\n\
               namespace mine API { constexpr int value() { return 7; } }\n\
               using namespace mine;\nint main() { return value() != 7; }\n";
    write(&dir, "attr.cpp", src);
    write(
        &dir,
        "attr-moved.cpp",
        &src.replace("namespace mine API {", "namespace destination { namespace mine API {")
            .replace("return 7; } }", "return 7; } } }")
            .replace("using namespace mine", "using namespace destination::mine"),
    );
    for compat in [19, 22] {
        for source in ["attr.cpp", "attr-moved.cpp"] {
            compile(&dir, compat, &["-fsyntax-only", source], 0, |fe| {
                let answer = queries(fe).pop().unwrap().unwrap();
                let [opening] = answer.nominated.openings.as_slice() else { panic!("{answer:?}") };
                assert!(opening.definition.not_spelled && opening.definition.has_attrs);
                assert_eq!(fe.sm.span_text(opening.definition.name.unwrap()), Some("mine"));
            });
            clang_case(&dir, compat, source, None);
        }
    }
}

#[test]
fn libstdcxx_visibility_attributes_allow_using_namespace_std() {
    let dir = scratch("using-openings-libstdcxx");
    let src = "#if __has_include(<string>) && __has_include(<vector>) && __has_include(<chrono>)\n\
               #include <string>\n#include <vector>\n#include <chrono>\n\
               constexpr bool wp4680_has_libstdcxx = true;\n\
               using namespace std;\n\
               int main() { return !(string(\"x\").size() == 1 &&\n\
                 vector<int>{7}.front() == 7 && chrono::seconds{1}.count() == 1); }\n\
               #else\nint main() { return 0; }\n#endif\n";
    write(&dir, "stdlib.cpp", src);
    // The installed headers are the host's, so not [`TARGET`]'s everywhere.
    let host = format!("--target={}", kiln_driver::toolchain::Target::host().triple);
    for compat in [19, 22] {
        let args = [&host[..], "-stdlib=libstdc++", "-fsyntax-only", "stdlib.cpp"];
        compile(&dir, compat, &args, 0, |fe| {
            let ast = fe.ast;
            let sentinel = ast.symbols().intern("wp4680_has_libstdcxx");
            if !ast.decls.ids().any(|d| ast.decls.get(d).name().as_ident() == Some(sentinel)) {
                let test = "libstdcxx_visibility_attributes_allow_using_namespace_std";
                let why = "no libstdc++ headers on this host";
                toolchain::missing(toolchain::REQUIRE_GCC, test, why);
                return;
            }
            let main_directive = fe.ast.written_refs.iter().find_map(|(id, row)| {
                (row.role == RefRole::UsingDirective
                    && fe.sm.offset_of(row.range.lo).map(|(file, _)| file) == fe.main_file)
                    .then_some(id)
            });
            let id = main_directive.expect("missing written using-directive in the consumer");
            let index = UsingDirectiveOpeningIndex::new(fe.ast, fe.sm, fe.pp.record().unwrap());
            let answer = index.query(id).unwrap();
            assert!(
                answer.nominated.openings.iter().any(|opening| {
                    opening.definition.has_attrs && opening.definition.not_spelled
                }),
                "{answer:?}"
            );
        });
        clang_case(&dir, compat, "stdlib.cpp", None);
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
