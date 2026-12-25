//! Attributes of the earlier declarations of a class or variable template
//! on a specialization formed from a module's declaration image
//! (spec/sema-templates.md "Attributes of a specialization", WP-5800;
//! [dcl.align]/6, GNU `aligned`). The importer is a conformance test; the
//! conformance runner compiles the interface together with it, here the
//! image is read, or the module replayed. The reader completes the
//! specializations before the alignment operands are in
//! (`bmi_image/alignfix.rs`).
//!
//! The second test compares the routes: the same declarations as text,
//! from a PCH, a module replayed and a module's declaration image, all
//! written by the compiler that reads them. The third does the same with
//! friend declarations that only the reader has: a class instantiated in the
//! file stays as it is, a later one has their `packed` / `aligned` (WP-6197).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn corpus(file: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/conformance/dcl.attr.grammar/");
    format!("{dir}{file}")
}

/// Runs kiln++ in `dir`; asserts success; returns stderr.
fn ok(dir: &Path, args: &[&str]) -> String {
    let o = Command::new(kilnpp())
        .args(["-std=c++20", "-v"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    assert_eq!(o.status.code(), Some(0), "kiln++ {args:?}:\n{stderr}");
    stderr
}

#[test]
fn specializations_have_the_earlier_declarations_attributes() {
    let d = scratch("redecl_attrs");
    let interface = corpus("Inputs/template-redecl-held.cppm");
    let user = corpus("template-redecl-class-held-module.cpp");
    let file = "-fmodule-file=template_redecl_held=m.pcm";
    for target in ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-unknown-linux-gnu"] {
        let v = ok(&d, &[target, "-fkiln-bmi-image", "--precompile", &interface, "-o", "m.pcm"]);
        assert!(v.contains("with a declaration image of "), "{v}");
        let v = ok(&d, &[target, "-fkiln-bmi-image", file, "-fsyntax-only", &user]);
        let note = "note: imported 'template_redecl_held' from its declaration image";
        assert!(v.lines().any(|l| l == note), "{v}");
        ok(&d, &[target, "-fno-kiln-bmi-image", file, "-fsyntax-only", &user]);
    }
}

/// The declarations; `EXPORT` is `export` in the module interface. The
/// constants are stored in the module file.
const DECLS: &str = "\
EXPORT template <class T> struct __attribute__((packed)) P;
EXPORT template <class T> struct P { char c; T i; };
EXPORT template <class T> struct __attribute__((aligned(64))) A;
EXPORT template <class T> struct A { char c; T i; };
EXPORT template <class U> struct O { struct __attribute__((packed)) M; };
template <class U> struct O<U>::M { char c; U i; };
EXPORT template <class T> extern __attribute__((aligned(64))) T v;
EXPORT template <class T> T v = 1;
EXPORT template <class T> extern T late;
EXPORT template <class T> alignas(64) T late = 1;
EXPORT template <class T, int N> T part = 1;
template <class T> extern T part<T, 1>;
template <class T> alignas(64) T part<T, 1> = 1;
template <class T> extern __attribute__((aligned(32))) T part<T, 2>;
template <class T> __attribute__((aligned(sizeof(T) * 16))) T part<T, 2> = 1;
EXPORT struct Held { char c; P<int> p; A<int> a; };
EXPORT inline constexpr unsigned long size_p = sizeof(P<int>), align_p = alignof(P<int>);
EXPORT inline constexpr unsigned long size_a = sizeof(A<int>), align_a = alignof(A<int>);
";

/// `stored` has the interface's constants, `here` the same specializations
/// asked again, `fresh` ones only this unit forms.
const USE: &str = "\
extern \"C\" {
unsigned long stored[] = {size_p, align_p, size_a, align_a};
unsigned long here[] = {sizeof(P<int>), alignof(P<int>), sizeof(A<int>), alignof(A<int>),
                        sizeof(O<int>::M), sizeof(Held)};
unsigned long fresh[] = {sizeof(P<short>), alignof(P<short>), sizeof(A<short>),
                         alignof(A<short>), sizeof(O<short>::M)};
}
int *use[] = {&v<int>, &late<int>, &part<int, 1>, &part<int, 2>};
";

/// The line of `ir` that `has` holds for.
fn line(ir: &str, has: impl Fn(&str) -> bool) -> String {
    ir.lines().find(|l| has(l)).expect("a global").to_owned()
}

/// The initializer of array `name` in `ir`.
fn array(ir: &str, name: &str) -> Vec<u64> {
    let l = line(ir, |l| l.starts_with(&format!("@{name} = ")));
    let (_, init) = l.split_once("] [").unwrap();
    let (init, _) = init.split_once(']').unwrap();
    init.split(", ").map(|v| v.strip_prefix("i64 ").unwrap().parse().unwrap()).collect()
}

/// The initializers of the three arrays in `ir` and the alignments of the
/// variables `use` names, in order.
fn answers(ir: &str) -> Vec<Vec<u64>> {
    // `_Z1vIiE`, in the module `_ZW1r1vIiE`.
    let align = |suffix: &str| {
        let l = line(ir, |l| l.starts_with('@') && l.contains(&format!("{suffix} = ")));
        l.rsplit_once("align ").unwrap().1.parse().unwrap()
    };
    let vars = ["1vIiE", "4lateIiE", "4partIiLi1EE", "4partIiLi2EE"].map(align).to_vec();
    vec![array(ir, "stored"), array(ir, "here"), array(ir, "fresh"), vars]
}

/// Asserts that `answers` gives `want` for `user` after the text `header`, after
/// a PCH of it, and after `import r;` of `interface`, replayed and from its
/// declaration image.
fn every_route(
    name: &str,
    [header, interface, user]: [&str; 3],
    answers: impl Fn(&str) -> Vec<Vec<u64>>,
    want: &[Vec<u64>],
) {
    let d = scratch(name);
    let write = |file: &str, text: &str| std::fs::write(d.join(file), text).unwrap();
    write("r.h", header);
    write("r.cppm", &format!("export module r;\n{interface}"));
    write("text.cpp", &format!("#include \"r.h\"\n{user}"));
    write("pch.cpp", user);
    write("import.cpp", &format!("import r;\n{user}"));
    let from_image = "note: imported 'r' from its declaration image";
    for target in ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-unknown-linux-gnu"] {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let run = |args: &[&str]| ok(&d, &[&[target, level][..], args].concat());
            let emit = |args: &[&str]| {
                let v = run(&[&["-S", "-emit-llvm", "-o", "u.ll"][..], args].concat());
                (v, answers(&std::fs::read_to_string(d.join("u.ll")).unwrap()))
            };
            let (_, text) = emit(&["text.cpp"]);
            assert_eq!(text, want, "text {target} {level}");

            run(&["-x", "c++-header", "r.h", "-o", "r.pch"]);
            let (v, pch) = emit(&["-include-pch", "r.pch", "pch.cpp"]);
            assert!(v.contains("snapshot matches; restoring it"), "{v}");
            assert_eq!(pch, want, "PCH {target} {level}");

            run(&["-fno-kiln-bmi-image", "--precompile", "r.cppm", "-o", "r.pcm"]);
            let (v, module) = emit(&["-fno-kiln-bmi-image", "-fmodule-file=r=r.pcm", "import.cpp"]);
            assert!(!v.contains(from_image), "{v}");
            assert_eq!(module, want, "module {target} {level}");

            run(&["-fkiln-bmi-image", "--precompile", "r.cppm", "-o", "i.pcm"]);
            let (v, image) = emit(&["-fkiln-bmi-image", "-fmodule-file=r=i.pcm", "import.cpp"]);
            assert!(v.lines().any(|l| l == from_image), "{v}");
            assert_eq!(image, want, "declaration image {target} {level}");
        }
    }
}

#[test]
fn every_route_gives_the_same_layout() {
    every_route(
        "redecl_attrs_routes",
        [&DECLS.replace("EXPORT ", ""), &DECLS.replace("EXPORT ", "export "), USE],
        answers,
        &[vec![5, 1, 64, 64], vec![5, 1, 64, 64, 5, 128], vec![3, 1, 64, 64, 3], vec![64; 4]],
    );
}

/// `reads` completes `P<char16_t>` and asks for no layout.
const PLAIN: &str = "\
template <class T> struct P { char c; T i; };
template <class T> struct A { char c; T i; };
template <class U> struct K { struct M { char c; U i; }; struct G; };
struct Holds { char c; P<int> p; A<int> a; };
extern P<long long> *incomplete;
inline char reads(P<char16_t> *p) { return p->c; }
inline constexpr unsigned long size_p = sizeof(P<int>), size_a = sizeof(A<int>);
inline constexpr unsigned long size_m = sizeof(K<int>::M);
";

const FRIENDS: &str = "\
struct F {
  template <class T> friend struct __attribute__((packed)) ::P;
  template <class T> friend struct __attribute__((aligned(64))) ::A;
};
template <class U> struct K<U>::G { friend struct __attribute__((packed)) M; };
extern \"C\" {
unsigned long stored[] = {size_p, size_a, size_m};
unsigned long here[] = {sizeof(P<int>), sizeof(A<int>), sizeof(K<int>::M), sizeof(Holds),
                        sizeof(P<char16_t>)};
unsigned long fresh[] = {sizeof(P<long long>), sizeof(P<short>), sizeof(A<short>),
                         sizeof(K<short>::M)};
}
";

/// The numbers are g++ 13, 14 and 16.1's for the text.
#[test]
fn a_later_friend_leaves_what_is_instantiated() {
    every_route(
        "redecl_attrs_friends",
        [PLAIN, &format!("export extern \"C++\" {{\n{PLAIN}}}\n"), FRIENDS],
        |ir| ["stored", "here", "fresh"].map(|a| array(ir, a)).to_vec(),
        &[vec![8, 8, 8], vec![8, 8, 8, 20, 4], vec![9, 3, 64, 3]],
    );
}
