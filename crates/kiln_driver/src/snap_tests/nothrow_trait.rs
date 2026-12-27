//! WP-5832 ([meta.unary.prop], [except.spec]/6, [temp.res.general]/6):
//! a nothrow trait over non-dependent types that a module's template names
//! keeps its value in an importer that reads the module's declaration
//! image: as a constant the interface stored, through an instantiation the
//! interface made, and through one the importer makes, also of a trait
//! whose evaluation at the definition was put off (`Held`). The other
//! routes are `tests/conformance/ext.traits/nothrow-trait-in-template*`.

use crate::pch_snapshot::Capture;

const MODULE: &str = "\
export module nothrow_trait;
struct Later;
export {
struct X { X() noexcept; X &operator=(const X &) noexcept; };
struct Y { Y(); Y &operator=(const Y &); };
struct No { X x; };
struct May { Y y; };
template <class U> struct Ptr { U *p; Ptr() noexcept(sizeof(U) == 4) {} };
struct Held { Ptr<Later> p; };
template <class C> constexpr int no = __is_nothrow_constructible(No) ? 1 : 2;
template <class C> constexpr int may = __is_nothrow_constructible(May) ? 1 : 2;
template <class C> constexpr int held = __is_nothrow_constructible(Held) ? 1 : 2;
template <class C> struct Assign {
  static constexpr int no = __is_nothrow_assignable(No &, const No &) ? 1 : 2;
  static constexpr int may = __is_nothrow_assignable(May &, const May &) ? 1 : 2;
};
}
struct Later { int i; };
export inline constexpr int stored = no<char> * 1000 + may<char> * 100 + held<char> * 10 + Assign<char>::no;
";

const IMPORTER: &str = "\
import nothrow_trait;
static_assert(stored == 1211);
static_assert(no<char> == 1 && may<char> == 2 && held<char> == 1);
static_assert(no<int> == 1 && may<int> == 2 && held<int> == 1);
static_assert(Assign<char>::no == 1 && Assign<char>::may == 2);
static_assert(Assign<int>::no == 1 && Assign<int>::may == 2);
int bound[stored == 1211 ? 1 : -1];
";

fn kiln(compat: &str, args: &[&str]) -> String {
    let args = ["-std=c++20", "-v", "-fkiln-bmi-image", compat]
        .iter()
        .chain(args)
        .map(|a| (*a).to_owned())
        .collect::<Vec<_>>();
    let capture = Capture::default();
    let io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(capture.clone()),
        stdin: Box::new(std::io::empty()),
    };
    let code = crate::run_as("kiln++", &args, io);
    let stderr = capture.text();
    assert_eq!(code, 0, "kiln++ {args:?}\n{stderr}");
    stderr
}

#[test]
fn nothrow_trait_values_survive_the_declaration_image() {
    let dir = std::env::temp_dir().join(format!("kiln-snap-wp5832-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (module, pcm) = (dir.join("nothrow_trait.cppm"), dir.join("nothrow_trait.pcm"));
    let main = dir.join("importer.cpp");
    std::fs::write(&module, MODULE).unwrap();
    std::fs::write(&main, IMPORTER).unwrap();
    let file = format!("-fmodule-file=nothrow_trait={}", pcm.display());
    let (module, pcm) = (module.to_str().unwrap(), pcm.to_str().unwrap());
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let made = kiln(compat, &["--precompile", module, "-o", pcm]);
        assert!(made.contains("with a declaration image of"), "{made}");
        let read = kiln(compat, &["-fsyntax-only", &file, main.to_str().unwrap()]);
        assert!(read.contains("imported 'nothrow_trait' from its declaration image"), "{read}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
