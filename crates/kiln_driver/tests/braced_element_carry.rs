//! WP-6087 (spec/ast.md §21.2 "Element of the class"): `T{y}` with a prvalue
//! `y` of the class is marked in the tree, and a precompiled header, a
//! module file of either kind and a declaration image keep the mark: the
//! names of the signatures, the overloads, the written extent and the
//! printed spelling are those of the source.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use kiln_abi::{Arch, Target};
use kiln_ast::decl::DeclKind;
use kiln_ast::exact_map::{
    DeclMap, ResolvedFileEdit, TextReplacement, UnmappedReason, file_identity_in_sm,
};
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::decl_identity_key;
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};
use scratch::scratch;

/// Three templates that only differ in `C{C{x}}`, `C(C{x})` and `C{x}`, and
/// one whose body makes the temporary again for each specialization.
const HEADER: &str = "\
struct C {
  int n;
  constexpr C(int v = 0) : n(v) {}
  constexpr C(const C &o) : n(o.n) {}
  constexpr int g() const { return n; }
};
template <class T> int f(T, int (*)[C{C{sizeof(T)}}.g()]) { return 1; }
template <class T> int f(T, int (*)[C(C{sizeof(T)}).g()], int) { return 2; }
template <class T> int f(T, int (*)[C{sizeof(T)}.g()], long) { return 3; }
template <class T> auto r(T) -> decltype(C{C{sizeof(T)}}.n) { return 4; }
template <class T> int body(T t) { return C{C{t}}.g() + C{(C{t})}.g(); }
template <class X> struct M {
  template <class T> auto m(T) -> decltype(C{C{sizeof(T)}}.n) { return 5; }
  template <class T> friend auto fr(M, T) -> decltype(C{C{sizeof(T)}}.n) { return 6; }
};
";

const USE: &str = "\
int a[4];
int use() { return f(1, &a) + f(1, &a, 1) + f(1, &a, 1L) + r(1) + body(1) + M<int>().m(1) + fr(M<int>(), 1); }
";

/// clang 22's names of the signatures; clang 19's too but for the last two,
/// where it writes `cv` for the inner `C{x}` (kiln has clang 22's at both).
const NAMES: [&str; 6] = [
    "_Z1fIiEiT_PAcldttl1CtlS1_stS0_EE1gE_i",
    "_Z1fIiEiT_PAcldtcv1CtlS1_stS0_E1gE_ii",
    "_Z1fIiEiT_PAcldttl1CstS0_E1gE_il",
    "_Z1rIiEDtdttl1CtlS0_stT_EE1nES1_",
    "_ZN1MIiE1mIiEEDtdttl1CtlS2_stT_EE1nES3_",
    "_Z2frIiEDtdttl1CtlS0_stT_EE1nE1MIiES1_",
];

fn kiln(dir: &Path, args: &[&str]) -> (String, String) {
    let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .args(["-std=c++20", "-w", "--target=x86_64-unknown-linux-gnu"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(0), "{args:?}\n{stderr}");
    (String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
}

/// The functions `args` defines or calls, by name.
fn functions(dir: &Path, args: &[&str]) -> BTreeSet<String> {
    let (ir, _) = kiln(dir, &[args, &["-S", "-emit-llvm", "-o", "-"]].concat());
    ir.split('@')
        .skip(1)
        .filter_map(|s| s.split('(').next())
        .filter(|s| {
            s.starts_with("_Z") && s.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
        })
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_precompiled_header_and_module_files_keep_the_braces() {
    let d = scratch("braced-element-carry");
    let write = |n: &str, s: &str| std::fs::write(d.join(n), s).unwrap();
    write("h.h", HEADER);
    write("t.cpp", &format!("#include \"h.h\"\n{USE}"));
    write("u.cpp", USE);
    write("m.cppm", &format!("export module m;\nexport extern \"C++\" {{\n{HEADER}}}\n"));
    write("um.cpp", &format!("import m;\n{USE}"));
    // Two modules with the declarations in their global module fragments:
    // one template each after the merge.
    for m in ["g1", "g2"] {
        let names = "export using ::C; export using ::f; export using ::r; export using ::body; \
                     export using ::M;";
        write(
            &format!("{m}.cppm"),
            &format!("module;\n#include \"h.h\"\nexport module {m};\n{names}\n"),
        );
    }
    write("ug.cpp", &format!("import g1;\nimport g2;\n{USE}"));
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let want = functions(&d, &[compat, "t.cpp"]);
        for n in NAMES {
            assert!(want.contains(n), "{compat}: no {n} in {want:?}");
        }
        kiln(&d, &[compat, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = [compat, "-include-pch", "h.pch"];
        for snapshot in ["-fkiln-pch-snapshot=check", "-fno-kiln-pch-snapshot"] {
            let got = functions(&d, &[&pch[..], &[snapshot, "u.cpp"]].concat());
            assert_eq!(got, want, "{compat} {snapshot}");
        }
        let kinds: [&[&str]; 3] =
            [&["-fkiln-bmi-kind=1"], &["-fkiln-bmi-kind=2"], &["-fkiln-bmi-image"]];
        for kind in kinds {
            for m in ["m", "g1", "g2"] {
                let (unit, file) = (format!("{m}.cppm"), format!("{m}.pcm"));
                let build = [&[compat, "-v"][..], kind, &["--precompile", &unit, "-o", &file]];
                let (_, notes) = kiln(&d, &build.concat());
                // A unit with a global module fragment never gets an image.
                let image = kind == ["-fkiln-bmi-image"] && m == "m";
                assert!(!image || notes.contains("with a declaration image"), "{m}: {notes}");
            }
            let m = [&[compat][..], kind, &["-fmodule-file=m=m.pcm", "um.cpp"]].concat();
            assert_eq!(functions(&d, &m), want, "{compat} {kind:?}");
            let files = ["-fmodule-file=g1=g1.pcm", "-fmodule-file=g2=g2.pcm", "ug.cpp"];
            let g = [&[compat][..], kind, &files].concat();
            assert_eq!(functions(&d, &g), want, "{compat} {kind:?}: two modules");
        }
    }
}

/// The braces are printed as written (clang prints `C{C{1}}` too), also
/// where a signature is printed.
#[test]
fn the_braces_are_printed() {
    let d = scratch("braced-element-print");
    std::fs::write(d.join("t.cpp"), HEADER).unwrap();
    let (tree, _) = kiln(&d, &["-fsyntax-only", "-fdump-ast", "t.cpp"]);
    assert!(tree.contains("C{C{sizeof(T)}}.g()"), "{tree}");
    assert!(tree.contains("C(C{sizeof(T)}).g()"), "{tree}");
}

/// `src` with its extents.
fn parsed(src: &str) -> (Ast, SourceManager, FileId) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let limits = ConstexprLimits::default();
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, limits);
    assert_eq!(engine.error_count(), 0);
    drop(engine);
    (tu.ast, sm, file)
}

/// The function templates named `name`.
fn templates(ast: &Ast, name: &str) -> Vec<DeclId> {
    let named = |d: &DeclId| {
        let n = ast.decls.get(*d);
        n.kind() == DeclKind::FunctionTemplate
            && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
    };
    ast.decls.ids().filter(named).collect()
}

/// `kiln_driver::decl_identity_key`: signatures that only differ in the
/// braces have a key each (the stored constants of a module file are looked
/// up by the same encoding). The element is a call and no member is read:
/// a signature with a constructor call or a materialized temporary has no key.
#[test]
fn the_braces_are_in_the_identity_key() {
    // One parameter list: only the expressions differ.
    let (ast, sm, _) = parsed(
        "\
struct C { int n; constexpr C(int v = 0) : n(v) {} constexpr C(const C &o) : n(o.n) {} };
C make(unsigned long);
template <class T> auto f(T) -> decltype(sizeof(C{make(sizeof(T))}) + sizeof(T));
template <class T> auto f(T) -> decltype(sizeof(C(make(sizeof(T)))) + sizeof(T));
template <class T> auto f(T) -> decltype(sizeof(make(sizeof(T))) + sizeof(T));
",
    );
    let all = templates(&ast, "f");
    assert_eq!(all.len(), 3);
    let keys: BTreeSet<_> =
        all.into_iter().map(|t| decl_identity_key(&ast, &sm, t, None).unwrap()).collect();
    assert_eq!(keys.len(), 3, "two of the three signatures share a key");
}

/// `DeclMap`: a macro changed from `C{C{x}}` to `C(C{x})` changes the
/// signature that uses it; the text of the declaration is the same.
#[test]
fn the_braces_are_in_the_signature_that_a_declaration_map_compares() {
    let rest = "\
struct C { int n; constexpr C(int v = 0) : n(v) {} constexpr C(const C &o) : n(o.n) {} };
#ifdef B
#define W C(C{sizeof(T)})
#else
#define W C{C{sizeof(T)}}
#endif
template <class T> auto f(T) -> decltype(W.n);
template <class T> auto same(T) -> decltype(C{C{sizeof(T)}}.n);
";
    let (old, old_sm, old_file) = parsed(&format!("//         \n{rest}"));
    let (new, new_sm, _) = parsed(&format!("#define B 1\n{rest}"));
    let edits = [ResolvedFileEdit {
        file: file_identity_in_sm(&old_sm, old_file).unwrap(),
        replacements: vec![TextReplacement::new(0, 11, "#define B 1")],
    }];
    let map = DeclMap::build(&old, &old_sm, &new, &new_sm, &edits, &[]);
    let (f, same) = (templates(&old, "f")[0], templates(&old, "same")[0]);
    assert_eq!(map.get(same), Some(templates(&new, "same")[0]));
    assert_eq!(map.get(f), None);
    assert_eq!(map.unmapped_reason(f), Some(UnmappedReason::SignatureChanged));
}
