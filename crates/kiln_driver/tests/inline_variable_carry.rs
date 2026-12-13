//! `Ast::is_inline_variable` (spec/ast.md §29.7, WP-5175) on an imported
//! specialization ([module.import]): a module interface instantiates
//! the declaration of a class template specialization's `constexpr`
//! static data member (the repro reduced from real code: a base's member
//! named only by a derived class's using-declaration) and of a member
//! whose initializer would be ill-formed if instantiated. The importer
//! reads the member through its link to the pattern, under each module
//! file kind (1, 2 replayed, 2 with a declaration image), at
//! `-fclang-compat=19` and `22`: an inline variable, the bits as clang
//! has them (no `inline` before the initializer), the initializer still
//! not instantiated.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::DeclId;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// Runs `kiln++ args` in `dir`: (exit code, stderr).
fn kiln(dir: &Path, args: &[&str]) -> (i32, String) {
    let o =
        Command::new(kilnpp()).args(args).current_dir(dir).stdin(Stdio::null()).output().unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), stderr)
}

const UNIT: &str = "export module iv;\n\
export namespace legacy {\n\
template <class T> struct B { static constexpr bool P = false; };\n\
template <class T> struct I : B<T> { using B<T>::P; };\n\
struct H { I<int> v; };\n\
}\n\
export template <class T> struct L { static inline int w = T::missing; int x; };\n\
export L<int> l;\n\
export template <class T> struct OD { static const int x; };\n\
template <class T> inline const int OD<T>::x = 1;\n\
export template <class T> struct TC { static const int x; };\n\
template <class T> constexpr int TC<T>::x = 2;\n";

const MAIN: &str = "import iv;\n\
int f(legacy::H *h) { return h ? l.x + OD<int>::x + TC<long>::x : 0; }\n";

fn name(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

type MemberBits = (bool, bool, bool);
type OutOfLineBits = (bool, bool, bool, bool, bool);

/// `(bits, query, initializer)` of the first declaration of member `n`
/// of a specialization of the class template named `class`; `None` when
/// the importer has no such declaration.
fn member(ast: &Ast, class: &str, n: &str) -> Option<MemberBits> {
    let d = ast.decls.ids().find(|&d| {
        let node = ast.decls.get(d);
        node.kind() == DeclKind::Var
            && ast.first(d) == d
            && name(ast, d) == n
            && node.ctx().is_some_and(|c| name(ast, c) == class && ast.spec_info(c).is_some())
    })?;
    let x = ast.decls.var(d)?;
    Some((x.spec.is_inline(), ast.is_inline_variable(d), x.init.is_some()))
}

/// `(inline, inline_implied, constexpr, query, init)` of the instantiated
/// out-of-class definition of member `n` of a specialization of `class`.
fn member_out_of_line_def(ast: &Ast, class: &str, n: &str) -> Option<OutOfLineBits> {
    let d = ast.decls.ids().find(|&d| {
        let node = ast.decls.get(d);
        node.kind() == DeclKind::Var
            && ast.first(d) != d
            && !ast.is_in_class_static(d)
            && name(ast, d) == n
            && node.ctx().is_some_and(|c| name(ast, c) == class && ast.spec_info(c).is_some())
    })?;
    let x = ast.decls.var(d)?;
    Some((
        x.spec.is_inline(),
        x.spec.is_inline_implied(),
        x.spec.is_constexpr(),
        ast.is_inline_variable(d),
        x.init.is_some(),
    ))
}

/// Builds the unit with `kind` flags at `compat`, then reads the members
/// in the importer.
fn imported(
    tag: &str,
    compat: &str,
    kind: &[&str],
) -> ([Option<MemberBits>; 2], [Option<OutOfLineBits>; 2]) {
    let dir = scratch(tag);
    std::fs::write(dir.join("iv.cppm"), UNIT).unwrap();
    std::fs::write(dir.join("m.cpp"), MAIN).unwrap();
    let pcm = dir.join("iv.pcm");
    let pcm = pcm.to_str().unwrap();
    let mut cl =
        vec!["-v", "-std=c++20", compat, "--precompile", "-x", "c++-module", "iv.cppm", "-o", pcm];
    cl.extend_from_slice(kind);
    let (code, err) = kiln(&dir, &cl);
    assert_eq!(code, 0, "{tag}: {err}");
    let image = kind.contains(&"-fkiln-bmi-image");
    let written = if kind.contains(&"-fkiln-bmi-kind=1") { "as kind 1" } else { "as kind 2" };
    assert!(err.contains(written), "{tag}: {err}");
    assert_eq!(err.contains("with a declaration image of "), image, "{tag}: {err}");
    let file = format!("-fmodule-file=iv={pcm}");
    if image {
        let cl = ["-v", "-std=c++20", compat, "-fsyntax-only", "-fkiln-bmi-image", &file, "m.cpp"];
        let (code, err) = kiln(&dir, &cl);
        assert_eq!(code, 0, "{tag}: {err}");
        assert!(err.contains("imported 'iv' from its declaration image"), "{tag}: {err}");
    }
    let mut args: Vec<String> =
        ["-std=c++20", compat, "-fsyntax-only", &file].iter().map(|&s| s.to_owned()).collect();
    if image {
        args.push("-fkiln-bmi-image".to_owned());
    }
    args.push(dir.join("m.cpp").to_str().unwrap().to_owned());
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    let r = run_front_end("kiln++", &args, opts, |fe| {
        (
            [member(fe.ast, "B", "P"), member(fe.ast, "L", "w")],
            [member_out_of_line_def(fe.ast, "OD", "x"), member_out_of_line_def(fe.ast, "TC", "x")],
        )
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{tag}: {:?}", r.first_error);
    r.value.unwrap()
}

const KINDS: [(&str, &[&str]); 3] = [
    ("kind1", &["-fkiln-bmi-kind=1"]),
    ("kind2", &["-fkiln-bmi-kind=2", "-fno-kiln-bmi-image"]),
    ("kind2-image", &["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
];

#[test]
fn imported_member_reads_its_pattern() {
    for (tag, kind) in KINDS {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let tag = &format!("{tag}{}", &compat[compat.len() - 3..]);
            let ([p, w], [od, tc]) = imported(tag, compat, kind);
            // Not inline by its bits, the initializer not instantiated,
            // an inline variable all the same ([dcl.constexpr]/1, [dcl.inline]).
            assert_eq!(p, Some((false, true, false)), "{tag}: B<int>::P");
            assert_eq!(w, Some((false, true, false)), "{tag}: L<int>::w");
            // WP-5190: instantiated out-of-class definitions carry `inline`
            // (written vs implied) and `constexpr` across module imports.
            assert_eq!(od, Some((true, false, false, true, true)), "{tag}: OD<int>::x def");
            assert_eq!(tc, Some((true, true, true, false, true)), "{tag}: TC<long>::x def");
        }
    }
}
