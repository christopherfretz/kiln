//! Native snapshot and module-image coverage for namespace introduction rows.

use kiln_ast::names::DeclName;
use kiln_source::Span;

use super::{Check, OBSERVER};
use crate::pch_snapshot::Capture;
use crate::{NamespaceIntroductionVisibility as Visibility, namespace_introductions};

fn run(compat: u8, args: &[&str], observe: Option<Check>) -> String {
    let mut command_line = vec![format!("-fclang-compat={compat}")];
    command_line.extend(
        ["-std=c++20", "--target=aarch64-unknown-linux-gnu", "-fkiln-decl-extents"]
            .into_iter()
            .chain(args.iter().copied())
            .map(str::to_owned),
    );
    OBSERVER.with(|observer| *observer.borrow_mut() = observe);
    let stderr = Capture::default();
    let io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(stderr.clone()),
        stdin: Box::new(std::io::empty()),
    };
    assert_eq!(
        crate::run_as("kiln++", &command_line, io),
        0,
        "{command_line:?}\n{}",
        stderr.text()
    );
    OBSERVER
        .with(|observer| assert!(observer.borrow().is_none(), "missing end-of-unit observation"));
    stderr.text()
}

#[test]
fn first_introduction_includes_the_pch_prefix() {
    let dir = std::env::temp_dir().join(format!("kiln-introductions-pch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let header = dir.join("prefix.h");
    let main = dir.join("main.cpp");
    let pch = dir.join("prefix.pch");
    // [dcl.link]/7: a C-linkage entity can be introduced in a new namespace
    // even when the prefix already introduced it in another namespace.
    std::fs::write(
        &header,
        "namespace lib { int repeated(int); }\nnamespace A { extern \"C\" int cx(int); }\n",
    )
    .unwrap();
    std::fs::write(
        &main,
        "namespace lib { int repeated(int) { return 0; } }\nnamespace B { extern \"C\" int cx(int); }\n",
    )
    .unwrap();
    let [header, main, pch] = [&header, &main, &pch].map(|path| path.to_str().unwrap());

    for compat in [19, 22] {
        let produced = run(compat, &["-v", "-x", "c++-header", header, "-o", pch], None);
        assert!(produced.contains("snapshot written"), "{produced}");
        for (prefix, native) in [(["-include", header], false), (["-include-pch", pch], true)] {
            let used = run(
                compat,
                &["-v", "-fsyntax-only", "-fkiln-pch-snapshot=load", prefix[0], prefix[1], main],
                Some(Box::new(move |ast, sm, _| {
                    let rows = namespace_introductions(ast, sm).unwrap();
                    let [first, in_a, second, in_b] = rows.as_slice() else { panic!("{rows:?}") };
                    assert_eq!(first.entity, second.entity);
                    assert_eq!(first.visible, Visibility::Member);
                    assert_eq!(second.visible, Visibility::Member);
                    assert!(first.first_in_unit);
                    assert!(!second.first_in_unit);
                    assert_eq!(sm.is_snapshot_prefix_loc(first.begin), native);
                    assert!(!sm.is_snapshot_prefix_loc(second.begin));
                    let spelling = |row: &crate::NamespaceIntroduction| {
                        sm.span_text(Span::new(row.begin, row.end.unwrap()))
                    };
                    assert_eq!(spelling(first), Some("int repeated(int);"));
                    assert_eq!(spelling(second), Some("int repeated(int) { return 0; }"));
                    assert_eq!(in_a.name, DeclName::ident(ast.symbols().intern("cx")));
                    assert_eq!(in_b.name, in_a.name);
                    assert_eq!(in_a.entity, in_b.entity);
                    assert_ne!(in_a.namespace, in_b.namespace);
                    for row in [in_a, in_b] {
                        assert_eq!(row.visible, Visibility::Member);
                        assert!(row.first_in_unit);
                    }
                    assert_eq!(sm.is_snapshot_prefix_loc(in_a.begin), native);
                    assert!(!sm.is_snapshot_prefix_loc(in_b.begin));
                })),
            );
            if native {
                assert!(used.contains("snapshot matches; restoring it"), "{used}");
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn first_introduction_counts_only_this_module_unit() {
    let dir = std::env::temp_dir().join(format!("kiln-introductions-bmi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let interface = dir.join("intro.cppm");
    let consumer = dir.join("consumer.cpp");
    let pcm = dir.join("intro.pcm");
    std::fs::write(
        &interface,
        r#"
export module intro;
export extern "C++" {
namespace lib { int repeated(int); int imported_only(int); int opaque(int); }
}
"#,
    )
    .unwrap();
    std::fs::write(
        &consumer,
        r"
import intro;
namespace lib { int repeated(int) { return 0; } int opaque(char); }
",
    )
    .unwrap();
    let module = format!("-fmodule-file=intro={}", pcm.display());
    let [interface, consumer, pcm] =
        [&interface, &consumer, &pcm].map(|path| path.to_str().unwrap());

    for compat in [19, 22] {
        let image = "-fkiln-bmi-image";
        let produced = run(compat, &["-v", image, "--precompile", interface, "-o", pcm], None);
        assert!(produced.contains("with a declaration image of"), "{produced}");
        let used = run(
            compat,
            &["-v", "-fsyntax-only", image, &module, consumer],
            Some(Box::new(|ast, sm, _| {
                let name = |text| DeclName::ident(ast.symbols().intern(text));
                let lib = ast.lookup_local(ast.tu, name("lib")).single().unwrap();
                let imported_only = ast.lookup_local(lib, name("imported_only")).single().unwrap();
                assert_ne!(ast.modules.owner(imported_only).unit, 0);
                assert!(ast.decl_extents.imported_file_range_at(imported_only, 0).is_some());

                let rows = namespace_introductions(ast, sm).unwrap();
                let [repeated, opaque] = rows.as_slice() else { panic!("{rows:?}") };
                assert_eq!(repeated.name, name("repeated"));
                assert_eq!(repeated.visible, Visibility::Member);
                assert!(repeated.first_in_unit);
                assert_ne!(ast.modules.owner(repeated.entity).unit, 0);
                assert_eq!(opaque.name, name("opaque"));
                assert_eq!(opaque.visible, Visibility::Unproven);
                assert_eq!(opaque.name_kinds, None);
            })),
        );
        assert!(used.contains("imported 'intro' from its declaration image"), "{used}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
