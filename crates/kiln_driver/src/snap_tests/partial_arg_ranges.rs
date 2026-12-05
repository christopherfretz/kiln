//! WP-4646: record partial-head instantiation sites in every mode and
//! preserve them through PCH snapshots and native declaration images.

use kiln_ast::QualType;
use kiln_ast::decl::DeclKind;
use kiln_ast::types::TemplateArg;

use super::{Check, OBSERVER};
use crate::pch_snapshot::Capture;

const SOURCE: &str = include_str!("../../tests/fixtures/partial_argument_range.hpp");
const USE: &str = "using Selected = typename Partial<allocator<int>>::type;\n";

fn kiln(flags: &[&str], args: &[&str], check: Option<Check>) -> String {
    let args = flags.iter().chain(args).map(|s| (*s).to_owned()).collect::<Vec<_>>();
    OBSERVER.with(|o| *o.borrow_mut() = check);
    let capture = Capture::default();
    let io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(capture.clone()),
        stdin: Box::new(std::io::empty()),
    };
    let code = crate::run_as("kiln++", &args, io);
    let stderr = capture.text();
    assert_eq!(code, 0, "kiln++ {args:?}\n{stderr}");
    OBSERVER.with(|o| assert!(o.borrow().is_none(), "end-of-unit observer did not run"));
    stderr
}

fn check_poi(file: &str, source: &str) -> Check {
    let offset = u32::try_from(source.find("A::template rebind").unwrap()).unwrap();
    let file = file.to_owned();
    Box::new(move |ast, sm, _| {
        let allocator = ast.symbols().get("allocator").unwrap();
        let mut specs = ast.decls.ids().filter_map(|d| {
            let decl = ast.decls.get(d);
            if decl.kind() != DeclKind::CXXRecord || decl.name().as_ident() != Some(allocator) {
                return None;
            }
            let (_, spec) = ast.spec_info(d)?;
            (ast.types.args(spec.args) == [TemplateArg::ty(QualType::INT)])
                .then_some(spec.point_of_instantiation)
        });
        let loc = specs.next().expect("allocator<int> was instantiated");
        assert!(specs.next().is_none());
        for loc in [sm.spelling_loc(loc), sm.expansion_loc(loc)] {
            let (actual_file, actual_offset) = sm.offset_of(loc).unwrap();
            assert_eq!((sm.file_name(actual_file), actual_offset), (file.as_str(), offset));
        }
    })
}

#[test]
fn partial_argument_instantiation_site_survives_pch_and_bmi() {
    let dir = std::env::temp_dir().join(format!("kiln-snap-wp4646-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name| dir.join(name).into_os_string().into_string().unwrap();
    let (header, pch, pch_main) = (path("p.h"), path("p.pch"), path("use-pch.cpp"));
    let (module, pcm, bmi_main) = (path("partial_ranges.cppm"), path("p.pcm"), path("use-bmi.cpp"));
    let module_file = format!("-fmodule-file=partial_ranges={pcm}");
    let direct = path("direct.cpp");
    std::fs::write(&direct, SOURCE).unwrap();
    // Keep the first use in an imported declaration's source file while
    // deferring instantiation until the consumer supplies its argument.
    let deferred = format!(
        "{}template<class T> using Select = typename Partial<allocator<T>>::type;\n",
        SOURCE.strip_suffix(USE).unwrap()
    );

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for mode in ["", "-fkiln-written-refs", "-fkiln-written-ref-keys"] {
            let all_flags = ["-std=c++20", compat, mode];
            let flags = if mode.is_empty() { &all_flags[..2] } else { &all_flags[..] };
            kiln(flags, &["-fsyntax-only", &direct], Some(check_poi(&direct, SOURCE)));
            for warm in [false, true] {
                let (prefix, suffix) = if warm {
                    (SOURCE, "using Imported = Selected;\n")
                } else {
                    (deferred.as_str(), "using Selected = Select<int>;\n")
                };
                std::fs::write(&header, prefix).unwrap();
                std::fs::write(&pch_main, suffix).unwrap();
                kiln(flags, &["-x", "c++-header", &header, "-o", &pch], None);
                let stderr = kiln(
                    flags,
                    &["-v", "-fsyntax-only", "-include-pch", &pch, &pch_main],
                    Some(check_poi(&header, prefix)),
                );
                assert!(stderr.contains("snapshot matches; restoring it"), "{stderr}");

                let interface = format!("export module partial_ranges;\nexport {{\n{prefix}}}\n");
                std::fs::write(&module, &interface).unwrap();
                std::fs::write(&bmi_main, format!("import partial_ranges;\n{suffix}")).unwrap();
                kiln(flags, &["-fkiln-bmi-image", "--precompile", &module, "-o", &pcm], None);
                for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
                    let stderr = kiln(
                        flags,
                        &["-v", "-fsyntax-only", image, &module_file, &bmi_main],
                        Some(check_poi(&module, &interface)),
                    );
                    if image == "-fkiln-bmi-image" {
                        assert!(
                            stderr.contains("imported 'partial_ranges' from its declaration image"),
                            "{stderr}"
                        );
                    }
                }
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
