//! WP-4215: the declaration attached to a written name survives PCH and
//! BMI declaration image restoration in either substitution-key mode.
use std::path::PathBuf;

use kiln_ast::decl::DeclKind;
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{QualLink, RefRole};

use super::{Check, OBSERVER};
use crate::pch_snapshot::Capture;

const SOURCE: &str = "\
namespace n {
struct Tag;
void invited();
void run();
template<class T> void inst(T) {}
template<class T> struct Box {};
}
struct Holder {
  friend struct n::Tag;
  friend void n::invited();
};
void n::run() {}
template<class T> struct n::Box<T*> {};
template<> struct n::Box<int> {};
extern template void n::inst<int>(int);
struct n::Tag *p;
";

const INST_CLASS: &str = "extern template struct n::Box<double>;\n";
const RECORDING: &str = "-fkiln-written-refs";
const KEY_MODES: [&[&str]; 2] = [&[], &["-fkiln-written-ref-keys"]];

fn scratch(mode: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kiln-snap-wp4215-{mode}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn kiln(keys: &[&str], args: &[&str], check: Option<Check>) -> String {
    let args = keys.iter().chain(args).map(|s| (*s).to_owned()).collect::<Vec<_>>();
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

fn observe_declared(preamble_lines: u32, has_class_inst: bool) -> Check {
    Box::new(move |ast, sm, _| {
        let refs = &ast.written_refs;
        let line = |loc| sm.line_col(loc).unwrap().line;
        let row_at = |offset, token| {
            let (id, row) = refs
                .iter()
                .find(|(_, r)| {
                    sm.span_text(r.range) == Some(token)
                        && line(r.range.lo) == preamble_lines + offset
                })
                .unwrap_or_else(|| panic!("missing {token} on source line {offset}"));
            let QualLink::Entry(q) = row.qualifier.link() else { panic!("{row:?}") };
            assert_eq!(sm.span_text(refs.get(q).range), Some("n"));
            (id, row)
        };
        for (offset, token, role, kind) in [
            (9, "Tag", RefRole::Elaborated, DeclKind::Friend),
            (10, "invited", RefRole::Elaborated, DeclKind::Friend),
            (12, "run", RefRole::Redecl, DeclKind::Function),
            (13, "Box", RefRole::SpecTarget, DeclKind::CXXRecord),
            (14, "Box", RefRole::SpecTarget, DeclKind::CXXRecord),
        ] {
            let (id, row) = row_at(offset, token);
            assert_eq!(row.role, role);
            let declared =
                refs.declared(id).unwrap_or_else(|| panic!("no declaration for {row:?}"));
            let d = ast.decls.get(declared);
            assert_eq!(d.kind(), kind);
            assert_eq!(line(d.loc()), preamble_lines + offset);
            assert_ne!(row.entity, Some(declared));
            if role == RefRole::Redecl {
                assert_eq!(row.entity.map(|d| ast.first(d)), Some(ast.first(declared)));
                assert_eq!(row.enclosing, Some(declared));
            } else if token == "Tag" {
                assert_eq!(ast.decls.get(row.enclosing.unwrap()).kind(), DeclKind::CXXRecord);
            } else if kind == DeclKind::CXXRecord {
                let template = if offset == 13 {
                    ast.partial_spec_info(declared).unwrap().1.template
                } else {
                    let (_, spec) = ast.spec_info(declared).unwrap();
                    assert_eq!(spec.kind, SpecKind::ExplicitSpecialization);
                    spec.template
                };
                assert_eq!(row.entity.map(|d| ast.first(d)), Some(ast.first(template)));
                assert_eq!(row.enclosing, Some(declared));
            }
        }
        for (offset, token) in [(15, "inst"), (17, "Box")] {
            if offset == 17 && !has_class_inst {
                continue;
            }
            let (id, row) = row_at(offset, token);
            assert_eq!(row.role, RefRole::SpecTarget);
            let d = refs.declared(id).unwrap_or_else(|| panic!("no instantiation for {row:?}"));
            let decl = ast.decls.get(d);
            assert_eq!(line(decl.loc()), preamble_lines + offset);
            if offset == 15 {
                assert!(decl.misc().expl_inst_directive());
                assert_ne!(ast.first(d), d);
            } else {
                assert_eq!(ast.first(d), d);
            }
            assert_ne!(row.entity, Some(d));
            assert_ne!(row.entity, Some(ast.first(d)));
            assert!(
                ast.explicit_inst_qualifiers(d)
                    .any(|(loc, nns)| { nns.is_some() && line(loc) == preamble_lines + offset })
            );
        }
        let (id, row) = row_at(16, "Tag");
        assert_eq!(row.role, RefRole::Type);
        assert_eq!(refs.declared(id), None);
    })
}

#[test]
fn written_declarations_survive_pch_restore() {
    let dir = scratch("written-declarations-pch");
    let header = dir.join("names.h");
    let pch = dir.join("names.pch");
    let main = dir.join("main.cpp");
    std::fs::write(&header, format!("{SOURCE}{INST_CLASS}")).unwrap();
    std::fs::write(&main, "\n").unwrap();
    let (header, pch, main) =
        (header.to_str().unwrap(), pch.to_str().unwrap(), main.to_str().unwrap());
    for keys in KEY_MODES {
        kiln(keys, &["-std=c++20", RECORDING, "-x", "c++-header", header, "-o", pch], None);
        let args = [
            "-std=c++20",
            RECORDING,
            "-fsyntax-only",
            "-v",
            "-fkiln-pch-snapshot=load",
            "-include-pch",
            pch,
            main,
        ];
        let stderr = kiln(keys, &args, Some(observe_declared(0, true)));
        assert!(stderr.contains("snapshot matches; restoring it"), "{stderr}");
        assert!(!stderr.contains("the header is replayed"), "{stderr}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn written_declarations_survive_bmi_image_import() {
    let dir = scratch("written-declarations-bmi");
    let module = dir.join("declared_carry.cppm");
    let pcm = dir.join("declared_carry.pcm");
    let main = dir.join("main.cpp");
    std::fs::write(&module, format!("export module declared_carry;\n{SOURCE}")).unwrap();
    std::fs::write(&main, "import declared_carry;\n").unwrap();
    let module_file = format!("-fmodule-file=declared_carry={}", pcm.display());
    let (module, pcm, main) =
        (module.to_str().unwrap(), pcm.to_str().unwrap(), main.to_str().unwrap());
    for keys in KEY_MODES {
        let image = "-fkiln-bmi-image";
        kiln(keys, &["-std=c++20", RECORDING, image, "--precompile", module, "-o", pcm], None);
        let args = ["-std=c++20", RECORDING, image, "-fsyntax-only", "-v", &module_file, main];
        let stderr = kiln(keys, &args, Some(observe_declared(1, false)));
        assert!(
            stderr.contains("imported 'declared_carry' from its declaration image"),
            "{stderr}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
