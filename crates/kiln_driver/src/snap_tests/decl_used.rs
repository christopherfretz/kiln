//! WP-4516 ([basic.def.odr], [temp.explicit]): canonical `USED` flags in
//! the importing unit after PCH restore, BMI replay or BMI image import.
//! Clang 19 and 22 agree on the source and PCH cases and on the declarations
//! formed by the module consumer. Clang 22.1.8's full BMI AST dump also
//! prints `used` on the imported controls and the imported template pattern.

use std::path::{Path, PathBuf};

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::ids::DeclId;
use kiln_ast::templates::SpecKind;

use super::{Check, OBSERVER};
use crate::pch_snapshot::Capture;

// Redeclarations make it possible to catch a used bit that lands on the
// definition alone. The producer uses one function and variable before
// serialization. A decltype mention and an untouched name stay unused.
const DECLARATIONS: &str = "\
namespace carry {
int used_before_fn();
int used_after_fn();
int untouched_fn();
int unevaluated_fn();
extern int used_before_var;
extern int used_after_var;
extern int untouched_var;
extern int unevaluated_var;

inline int used_before_fn() { return 1; }
inline int used_after_fn() { return 2; }
inline int untouched_fn() { return 3; }
inline int unevaluated_fn() { return 4; }
inline int used_before_var = 5;
inline int used_after_var = 6;
inline int untouched_var = 7;
inline int unevaluated_var = 8;

inline int producer_read() { return used_before_fn() + used_before_var; }
using Mention = decltype(unevaluated_fn() + unevaluated_var);
template<class T> int imported_template(T x) { return int(x); }
}
";

const CONSUMER_DECLS: &str = "\
extern template int carry::imported_template<int>(int);
template<class T> int consumer_template(T x) { return int(x); }
extern template int consumer_template<int>(int);
int consumer_fn();
int consumer_fn() { return 0; }
extern int consumer_var;
int consumer_var = 0;
";

const CONSUMER_USES: &str = "\
int consumer_read() {
  return carry::used_after_fn() + carry::used_after_var + carry::imported_template(1)
       + consumer_template(2) + consumer_fn() + consumer_var;
}
";

fn scratch(mode: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kiln-snap-wp4516-{mode}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_consumer(dir: &Path, imports: bool, uses: bool) -> PathBuf {
    let main = dir.join(if uses { "consumer-uses.cpp" } else { "consumer-decls.cpp" });
    let import = if imports { "import decl_used;\n" } else { "" };
    let body = if uses { CONSUMER_USES } else { "" };
    std::fs::write(&main, format!("{import}{CONSUMER_DECLS}{body}")).unwrap();
    main
}

fn first_decl(ast: &Ast, name: &str, spec: Option<SpecKind>) -> DeclId {
    let symbol = ast.symbols().get(name).expect("the fixture's identifier was interned");
    let mut matches = ast.decls.ids().filter(|&id| {
        let d = ast.decls.get(id);
        matches!(d.kind(), DeclKind::Function | DeclKind::Var)
            && d.name().as_ident() == Some(symbol)
            && ast.first(id) == id
            && ast.spec_info(id).map(|(_, s)| s.kind) == spec
    });
    let first =
        matches.next().unwrap_or_else(|| panic!("no first declaration for {name} {spec:?}"));
    assert!(matches.next().is_none(), "more than one first declaration for {name} {spec:?}");
    first
}

fn check_used(uses: bool) -> Check {
    Box::new(move |ast, _, _| {
        for (name, expected) in [
            ("used_before_fn", true),
            ("used_before_var", true),
            ("used_after_fn", uses),
            ("used_after_var", uses),
            ("consumer_fn", uses),
            ("consumer_var", uses),
            ("untouched_fn", false),
            ("untouched_var", false),
            ("unevaluated_fn", false),
            ("unevaluated_var", false),
        ] {
            let first = first_decl(ast, name, None);
            assert_eq!(ast.decls.get(first).has(DeclFlags::USED), expected, "{name} uses={uses}");
        }
        for name in ["imported_template", "consumer_template"] {
            let pattern = first_decl(ast, name, None);
            assert!(!ast.decls.get(pattern).has(DeclFlags::USED), "{name} pattern uses={uses}");
            let first = first_decl(ast, name, Some(SpecKind::ExplicitInstantiationDeclaration));
            assert_eq!(ast.decls.get(first).has(DeclFlags::USED), uses, "extern template {name}");
        }
    })
}

fn kiln(args: &[&str], check: Option<Check>) -> String {
    let args = std::iter::once("-std=c++20")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect::<Vec<_>>();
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

#[test]
fn used_flags_survive_pch_restore() {
    let dir = scratch("pch");
    let header = dir.join("declarations.h");
    let pch = dir.join("declarations.pch");
    std::fs::write(&header, DECLARATIONS).unwrap();
    let (header, pch) = (header.to_str().unwrap(), pch.to_str().unwrap());
    kiln(&["-x", "c++-header", header, "-o", pch], None);
    for uses in [false, true] {
        let main = write_consumer(&dir, false, uses);
        let main = main.to_str().unwrap();
        kiln(&["-fsyntax-only", "-include", header, main], Some(check_used(uses)));
        let stderr = kiln(
            &["-fsyntax-only", "-v", "-fkiln-pch-snapshot=load", "-include-pch", pch, main],
            Some(check_used(uses)),
        );
        assert!(stderr.contains("snapshot matches; restoring it"), "{stderr}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn used_flags_survive_bmi_replay_and_image_import() {
    let dir = scratch("bmi");
    let module = dir.join("decl_used.cppm");
    let pcm = dir.join("decl_used.pcm");
    std::fs::write(&module, format!("export module decl_used;\nexport {{\n{DECLARATIONS}}}\n"))
        .unwrap();
    let module_file = format!("-fmodule-file=decl_used={}", pcm.display());
    let (module, pcm) = (module.to_str().unwrap(), pcm.to_str().unwrap());
    let image = "-fkiln-bmi-image";
    let stderr = kiln(&["-v", image, "--precompile", module, "-o", pcm], None);
    assert!(stderr.contains("with a declaration image"), "{stderr}");
    for uses in [false, true] {
        let main = write_consumer(&dir, true, uses);
        let main = main.to_str().unwrap();
        kiln(&["-fsyntax-only", "-fno-kiln-bmi-image", &module_file, main], Some(check_used(uses)));
        let stderr =
            kiln(&["-fsyntax-only", "-v", image, &module_file, main], Some(check_used(uses)));
        assert!(stderr.contains("imported 'decl_used' from its declaration image"), "{stderr}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
