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
";

const USE: &str = "\
int a[4];
int use() { return f(1, &a) + f(1, &a, 1) + f(1, &a, 1L) + r(1) + body(1); }
";

/// clang 19's and 22's names of the four signatures.
const NAMES: [&str; 4] = [
    "_Z1fIiEiT_PAcldttl1CtlS1_stS0_EE1gE_i",
    "_Z1fIiEiT_PAcldtcv1CtlS1_stS0_E1gE_ii",
    "_Z1fIiEiT_PAcldttl1CstS0_E1gE_il",
    "_Z1rIiEDtdttl1CtlS0_stT_EE1nES1_",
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
        let names = "export using ::C; export using ::f; export using ::r; export using ::body;";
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
