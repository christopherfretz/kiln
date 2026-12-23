//! The first name of a member access's qualifier stays bound as the
//! template's definition bound it (`ExprFlags::QUALIFIER_BOUND`,
//! spec/sema-templates.md, WP-5595) when the template comes from source
//! text, a PCH snapshot or a module's declaration image.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

/// Runs `kiln++ args` in `dir`: (exit code, stdout, stderr).
fn kiln(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let exe: PathBuf = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = Command::new(exe)
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
}

/// `T` is `Val`: it has a base `Base` (1) and names something else (2) `AL`
/// and `Base` itself.
const TEMPLATES: &str = "\
struct Base {
  constexpr int m() const { return 1; }
  template <class U> constexpr int o(U *) const { return 1; }
  constexpr int o(int) const { return 1; }
};
struct OB {
  constexpr int m() const { return 2; }
  template <class U> constexpr int o(U *) const { return 2; }
  constexpr int o(int) const { return 2; }
};
using AL = Base;
struct Rd { using AL = OB; };
struct Val : Base, OB, Rd {};
struct Names { struct Base : OB {}; };
template <class T> struct C;
template <class T> struct C<T *> : T {
  constexpr int f() const { return this->AL::m(); }
};
template <class T> struct O {
  template <class U> struct N : T {
    constexpr int f() const { return this->AL::m(); }
  };
};
template <class T> struct F : T {
  friend constexpr int fr(const F *c) { return c->AL::m(); }
};
template <class T> struct Q {
  struct K : Base {};
  constexpr int g(const K *k) const { return k->AL::m(); }
};
template <class T> struct P : T {
  constexpr int f() const { return this->AL::m(); }
};
template <class T> struct R;
template <class T> struct R<T *> : T, Base {
  constexpr int f() const { return this->Base::o((T *)0); }
};
";

/// clang 19 and 22 accept every line.
const USE: &str = "\
template <> struct Q<int>::K : Base, OB, Rd {};
constexpr F<Val> fv{};
constexpr Q<int>::K k{};
static_assert(C<Val *>().f() == 1);
static_assert(O<Val>::N<int>().f() == 1);
static_assert(fr(&fv) == 1);
static_assert(Q<int>().g(&k) == 2);
static_assert(P<Val>().f() == 1);
static_assert(R<Names *>().f() == 1);
";

const LEVELS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

/// Compiles `use.cpp` at `level` with `args` (every `static_assert` holds,
/// and stderr has `mark`) and returns its AST dump, headers included. In
/// the dump every dependent access but `k->AL::m()`, whose object's class
/// `K` does not enclose the use, is bound at the definition.
fn checked_dump(dir: &Path, level: &str, args: &[&str], mark: &str) -> String {
    let common = ["-std=c++20", level, "-fsyntax-only"];
    let args = [&common[..], &["-fdump-ast=all-files"], args, &["use.cpp"]].concat();
    let (code, dump, err) = kiln(dir, &args);
    assert_eq!(code, 0, "{args:?}: {err}");
    assert!(err.contains(mark), "{args:?}: {err}");
    let bound: Vec<bool> = dump
        .lines()
        .filter(|l| l.contains("CXXDependentScopeMemberExpr "))
        .map(|l| l.ends_with(" bound_qualifier"))
        .collect();
    assert_eq!(bound, [true, true, true, false, true, true], "{args:?}:\n{dump}");
    dump
}

#[test]
fn text_and_snapshot() {
    let dir = scratch("member-qualifier-pch");
    std::fs::write(dir.join("p.h"), TEMPLATES).unwrap();
    std::fs::write(dir.join("use.cpp"), USE).unwrap();
    for level in LEVELS {
        let text = checked_dump(&dir, level, &["-include", "p.h"], "");
        let make = ["-std=c++20", level, "-x", "c++-header", "p.h", "-o", "p.pch"];
        let (code, _, err) = kiln(&dir, &make);
        assert_eq!(code, 0, "{err}");
        let restored =
            checked_dump(&dir, level, &["-include-pch", "p.pch"], "snapshot-timing: restore");
        assert_eq!(restored, text, "{level}");
    }
}

#[test]
fn module_image() {
    let dir = scratch("member-qualifier-image");
    let unit = format!("export module quals;\nexport {{\n{TEMPLATES}}}\n");
    std::fs::write(dir.join("quals.cppm"), unit).unwrap();
    std::fs::write(dir.join("use.cpp"), format!("import quals;\n{USE}")).unwrap();
    for level in LEVELS {
        let common = ["-std=c++20", level, "-v", "-fkiln-bmi-image"];
        let make = ["--precompile", "quals.cppm", "-o", "quals.pcm"];
        let (code, _, err) = kiln(&dir, &[&common[..], &make].concat());
        assert_eq!(code, 0, "{err}");
        assert!(err.contains("with a declaration image of "), "{err}");
        let mark = "imported 'quals' from its declaration image";
        let read = ["-v", "-fkiln-bmi-image", "-fmodule-file=quals=quals.pcm"];
        checked_dump(&dir, level, &read, mark);
    }
}
