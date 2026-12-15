//! Shadow-chain identity through a native PCH and a BMI declaration image.

use std::cell::RefCell;
use std::rc::Rc;

use kiln_ast::Ast;
use kiln_ast::written_refs::RefRole;
use kiln_source::SourceManager;

use super::{Check, OBSERVER};
use crate::pch_snapshot::Capture;
use crate::{UsingDeclarationRoutes, spec_using_declaration_routes, using_declaration_routes};

const FORWARDERS: &str = "
namespace input { struct Item {}; }
namespace middle { using input::Item; }
namespace boundary { using middle::Item; }
namespace mixed { using namespace input; using namespace boundary; }
";
const USE: &str = "inline int inspect(mixed::Item *) { return 0; }\n";

fn run(compat: u8, args: &[&str], observer: Option<Check>) -> String {
    let mut cmd = vec![format!("-fclang-compat={compat}")];
    cmd.extend(
        ["-std=c++20", "--target=aarch64-unknown-linux-gnu", "-fkiln-written-refs"]
            .into_iter()
            .chain(args.iter().copied())
            .map(str::to_owned),
    );
    OBSERVER.with(|o| *o.borrow_mut() = observer);
    let stderr = Capture::default();
    let io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(stderr.clone()),
        stdin: Box::new(std::io::empty()),
    };
    assert_eq!(crate::run_as("kiln++", &cmd, io), 0, "{cmd:?}\n{}", stderr.text());
    OBSERVER.with(|o| assert!(o.borrow().is_none(), "missing end-of-unit observation"));
    stderr.text()
}

fn key_chain(ast: &Ast, sm: &SourceManager, prefix: bool) -> Vec<Box<[u8]>> {
    let id = ast
        .written_refs
        .iter()
        .find(|(_, row)| {
            row.role == RefRole::Type
                && sm.is_snapshot_prefix_loc(row.range.lo) == prefix
                && row.entity.is_some_and(|d| {
                    ast.decls
                        .get(d)
                        .name()
                        .as_ident()
                        .is_some_and(|n| ast.symbols().as_str(n) == "Item")
                })
        })
        .expect("type use reached both directly and through two using-declarations")
        .0;
    let answer = using_declaration_routes(ast, sm, id, None);
    let UsingDeclarationRoutes::Several { bindings, .. } = answer else { panic!("{answer:?}") };
    let [direct, forwarded] = bindings.as_slice() else { panic!("{bindings:?}") };
    assert!(direct.chain.is_empty());
    assert_eq!(direct.entity_key, forwarded.entity_key);
    assert_eq!(forwarded.chain.len(), 2);
    std::iter::once(direct.entity_key.clone())
        .chain(forwarded.chain.iter().map(|s| s.key.clone()))
        .collect()
}

fn observe(compat: u8, args: &[&str], prefix: bool) -> (Vec<Box<[u8]>>, String) {
    let keys = Rc::new(RefCell::new(Vec::new()));
    let saved = Rc::clone(&keys);
    let log = run(
        compat,
        args,
        Some(Box::new(move |ast, sm, _| *saved.borrow_mut() = key_chain(ast, sm, prefix))),
    );
    (Rc::try_unwrap(keys).unwrap().into_inner(), log)
}

#[test]
fn using_chains_survive_native_pch_restore() {
    let dir = std::env::temp_dir().join(format!("kiln-using-routes-pch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let header = dir.join("prefix.h");
    let pch = dir.join("prefix.pch");
    let main = dir.join("main.cpp");
    std::fs::write(&header, format!("{FORWARDERS}{USE}")).unwrap();
    std::fs::write(&main, "int main() {}\n").unwrap();
    let (header, pch, main) =
        (header.to_str().unwrap(), pch.to_str().unwrap(), main.to_str().unwrap());
    for compat in [19, 22] {
        let made = run(compat, &["-v", "-x", "c++-header", header, "-o", pch], None);
        assert!(made.contains("snapshot written"), "{made}");
        let (plain, _) = observe(compat, &["-fsyntax-only", "-include", header, main], false);
        let (restored, log) = observe(
            compat,
            &["-v", "-fsyntax-only", "-fkiln-pch-snapshot=load", "-include-pch", pch, main],
            true,
        );
        assert!(log.contains("snapshot matches; restoring it"), "{log}");
        assert_eq!(plain, restored);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

fn check_replaced_namespace_shadows(ast: &Ast, sm: &SourceManager, prefix: bool) {
    let refs = &ast.written_refs;
    let mut checked = 0;
    for (id, row) in refs.iter() {
        if row.role != RefRole::Expr || sm.span_text(row.range) != Some("replaced_pick") {
            continue;
        }
        assert_eq!(sm.is_snapshot_prefix_loc(row.range.lo), prefix);
        let answer = using_declaration_routes(ast, sm, id, None);
        let UsingDeclarationRoutes::Definition { candidates, .. } = answer else {
            panic!("{answer:?}");
        };
        assert_eq!(candidates.len(), 3);
        let (spec, _) = refs.specs_of(id).next().unwrap();
        let answer = spec_using_declaration_routes(ast, sm, spec, None);
        let UsingDeclarationRoutes::Several { bindings, .. } = answer else {
            panic!("{answer:?}");
        };
        assert_eq!(bindings.len(), 2);
        assert!(bindings.into_iter().all(|binding| candidates.contains(&Ok(binding))));
        checked += 1;
    }
    assert_eq!(checked, 2);
}

#[test]
fn replaced_namespace_shadows_survive_native_pch_restore() {
    let dir =
        std::env::temp_dir().join(format!("kiln-replaced-shadows-pch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let header = dir.join("prefix.h");
    let pch = dir.join("prefix.pch");
    let main = dir.join("main.cpp");
    std::fs::write(&header, include_str!("../../tests/using_declaration_routes/dependent.cpp"))
        .unwrap();
    std::fs::write(&main, "int main() {}\n").unwrap();
    let (header, pch, main) =
        (header.to_str().unwrap(), pch.to_str().unwrap(), main.to_str().unwrap());
    for compat in [19, 22] {
        let made = run(compat, &["-v", "-x", "c++-header", header, "-o", pch], None);
        assert!(made.contains("snapshot written"), "{made}");
        run(
            compat,
            &["-fsyntax-only", "-include", header, main],
            Some(Box::new(|ast, sm, _| check_replaced_namespace_shadows(ast, sm, false))),
        );
        let loaded = run(
            compat,
            &["-v", "-fsyntax-only", "-fkiln-pch-snapshot=load", "-include-pch", pch, main],
            Some(Box::new(|ast, sm, _| check_replaced_namespace_shadows(ast, sm, true))),
        );
        assert!(loaded.contains("snapshot matches; restoring it"), "{loaded}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn using_chains_survive_bmi_declaration_image_import() {
    let dir = std::env::temp_dir().join(format!("kiln-using-routes-bmi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let module = dir.join("routes.cppm");
    let pcm = dir.join("routes.pcm");
    let main = dir.join("main.cpp");
    std::fs::write(
        &module,
        format!(
            "export module routes;\n{}\n{USE}",
            FORWARDERS.replace("\nnamespace ", "\nexport namespace "),
        ),
    )
    .unwrap();
    std::fs::write(&main, "import routes;\ninline int use(mixed::Item *) { return 0; }\n").unwrap();
    let (module, pcm, main) =
        (module.to_str().unwrap(), pcm.to_str().unwrap(), main.to_str().unwrap());
    let imported = format!("-fmodule-file=routes={pcm}");
    for compat in [19, 22] {
        let (plain, _) = observe(compat, &["-fsyntax-only", "-x", "c++-module", module], false);
        let made = run(
            compat,
            &["-v", "-fkiln-bmi-image", "--precompile", "-x", "c++-module", module, "-o", pcm],
            None,
        );
        assert!(made.contains("with a declaration image"), "{made}");
        let (restored, log) =
            observe(compat, &["-v", "-fsyntax-only", "-fkiln-bmi-image", &imported, main], false);
        assert!(log.contains("imported 'routes' from its declaration image"), "{log}");
        assert_eq!(plain, restored);
    }
    std::fs::remove_dir_all(dir).unwrap();
}
