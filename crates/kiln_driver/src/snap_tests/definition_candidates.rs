//! Native PCH coverage for parse-independent candidate identities.

use std::cell::RefCell;
use std::rc::Rc;

use kiln_ast::written_refs::RefRole;
use kiln_source::SourceManager;

use super::{Check, OBSERVER};
use crate::pch_snapshot::Capture;
use crate::{DefinitionCandidates, NamespaceRename, definition_candidates};

fn run(compat: u8, args: &[&str], observe: Option<Check>) -> String {
    let mut cmd = vec![format!("-fclang-compat={compat}")];
    cmd.extend(
        ["-std=c++20", "--target=aarch64-unknown-linux-gnu", "-fkiln-written-refs"]
            .into_iter()
            .chain(args.iter().copied())
            .map(str::to_owned),
    );
    OBSERVER.with(|o| *o.borrow_mut() = observe);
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

fn keys(ast: &kiln_ast::Ast, sm: &SourceManager, prefix: bool) -> Vec<Box<[u8]>> {
    let mut all = Vec::new();
    for (id, row) in ast.written_refs.iter() {
        if row.role != RefRole::Expr || row.held_by_mangled_type().is_none() {
            continue;
        }
        let rename = NamespaceRename { from: &["legacy"], to: &["mason"] };
        let result = definition_candidates(ast, sm, id, Some(rename)).unwrap();
        let DefinitionCandidates::Closed(set) = result else { panic!("{result:?}") };
        assert_eq!(sm.is_snapshot_prefix_loc(row.range.lo), prefix);
        assert_eq!(set.len(), 2);
        all.extend(set.into_iter().map(|candidate| candidate.decl_key));
    }
    all.sort_unstable();
    assert_eq!(all.len(), 2);
    all
}

#[test]
fn definition_candidates_survive_native_pch_restore() {
    let dir = std::env::temp_dir().join(format!("kiln-candidate-pch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let header = dir.join("prefix.h");
    let pch = dir.join("prefix.pch");
    let main = dir.join("main.cpp");
    std::fs::write(
        &header,
        "namespace legacy { template<class T> void call(T); void call(int); }\n\
         template<class T> void user(T t) { legacy::call(t); }\n",
    )
    .unwrap();
    std::fs::write(&main, "int main() {}\n").unwrap();
    let (header, pch, main) =
        (header.to_str().unwrap(), pch.to_str().unwrap(), main.to_str().unwrap());
    for compat in [19, 22] {
        let made = run(compat, &["-v", "-x", "c++-header", header, "-o", pch], None);
        assert!(made.contains("snapshot written"), "{made}");
        let plain = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&plain);
        run(
            compat,
            &["-fsyntax-only", "-include", header, main],
            Some(Box::new(move |ast, sm, _| *record.borrow_mut() = keys(ast, sm, false))),
        );
        let loaded = run(
            compat,
            &["-v", "-fsyntax-only", "-fkiln-pch-snapshot=load", "-include-pch", pch, main],
            Some(Box::new(move |ast, sm, _| assert_eq!(keys(ast, sm, true), *plain.borrow()))),
        );
        assert!(loaded.contains("snapshot matches; restoring it"), "{loaded}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
