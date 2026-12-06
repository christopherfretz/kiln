//! Native PCH coverage for the exact-site namespace openings query.

use kiln_ast::written_refs::RefRole;

use super::{PP_OBSERVER, PpCheck};
use crate::UsingDirectiveOpeningIndex;
use crate::pch_snapshot::Capture;

fn kiln(compat: u8, args: &[&str], check: Option<PpCheck>) -> String {
    let mut command_line = vec![format!("-fclang-compat={compat}")];
    command_line.extend(
        [
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            "-fkiln-decl-extents",
            "-fkiln-written-refs",
            "-fkiln-pp-record",
        ]
        .into_iter()
        .chain(args.iter().copied())
        .map(str::to_owned),
    );
    PP_OBSERVER.with(|observer| *observer.borrow_mut() = check);
    let capture = Capture::default();
    let io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(capture.clone()),
        stdin: Box::new(std::io::empty()),
    };
    let status = crate::run_as("kiln++", &command_line, io);
    let stderr = capture.text();
    assert_eq!(status, 0, "{command_line:?}\n{stderr}");
    PP_OBSERVER.with(|observer| assert!(observer.borrow().is_none(), "no preprocessing record"));
    stderr
}

#[test]
fn using_directive_openings_use_the_native_pch_prefix_before_the_consumer() {
    let dir = std::env::temp_dir().join(format!("kiln-snap-wp4680-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let header = dir.join("prefix.h");
    let pch = dir.join("prefix.pch");
    let main = dir.join("main.cpp");
    std::fs::write(dir.join("nested.h"), "namespace legacy::Parent {}\n").unwrap();
    std::fs::write(
        &header,
        "#include \"nested.h\"\nnamespace Alias = legacy::Parent;\nusing namespace legacy::Parent;\nusing namespace Alias;\n",
    )
    .unwrap();
    std::fs::write(
        &main,
        "namespace Alias = legacy::Parent;\nusing namespace legacy::Parent;\nusing namespace Alias;\nnamespace legacy::Parent {}\n",
    )
    .unwrap();
    let (header, pch, main) =
        (header.to_str().unwrap(), pch.to_str().unwrap(), main.to_str().unwrap());
    for compat in [19, 22] {
        let produced = kiln(compat, &["-v", "-x", "c++-header", header, "-o", pch], None);
        assert!(produced.contains("snapshot written"), "{produced}");
        let check = Box::new(
            |ast: &kiln_ast::Ast,
             sm: &kiln_source::SourceManager,
             pp: Option<&kiln_pp::PpRecord>| {
                let index = UsingDirectiveOpeningIndex::new(ast, sm, pp.unwrap());
                let refs =
                    ast.written_refs.iter().filter(|(_, row)| row.role == RefRole::UsingDirective);
                let mut count = 0;
                for (id, row) in refs {
                    let found = index.query(id).unwrap();
                    assert_eq!(sm.is_snapshot_prefix_loc(row.range.lo), count < 2);
                    let qualifier = if count % 2 == 0 {
                        assert!(found.aliases.is_empty());
                        &found.qualifier
                    } else {
                        let prefix = count < 2;
                        assert_eq!(found.aliases.len(), if prefix { 1 } else { 2 });
                        assert_eq!(found.nominated.alias_declarations.len(), found.aliases.len());
                        let mut prefix_count = 0;
                        for alias in &found.aliases {
                            prefix_count +=
                                usize::from(sm.is_snapshot_prefix_loc(alias.extent.full.lo));
                            assert_eq!(sm.span_text(alias.extent.name), Some("Alias"));
                            assert_eq!(alias.target.namespace, found.nominated.namespace);
                            assert_eq!(alias.qualifier.len(), 1);
                            let [opening] = alias.qualifier[0].openings.as_slice() else {
                                panic!("{alias:?}");
                            };
                            assert!(sm.is_snapshot_prefix_loc(opening.definition.namespace_kw));
                        }
                        assert_eq!(prefix_count, 1);
                        &found.aliases[0].qualifier
                    };
                    assert_eq!(qualifier.len(), 1);
                    for part in [&qualifier[0], &found.nominated] {
                        let [opening] = part.openings.as_slice() else { panic!("{part:?}") };
                        assert!(sm.is_snapshot_prefix_loc(opening.definition.namespace_kw));
                        let file = sm.offset_of(opening.definition.namespace_kw).unwrap().0;
                        assert!(sm.file_name(file).ends_with("nested.h"));
                    }
                    count += 1;
                }
                assert_eq!(count, 4);
            },
        );
        let loaded = kiln(
            compat,
            &["-v", "-fsyntax-only", "-fkiln-pch-snapshot=load", "-include-pch", pch, main],
            Some(check),
        );
        assert!(loaded.contains("snapshot matches; restoring it"), "{loaded}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
