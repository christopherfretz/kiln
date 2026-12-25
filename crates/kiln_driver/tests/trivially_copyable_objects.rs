//! WP-6272: object files that share a `std::function` agree on where it
//! keeps the callable. libstdc++ stores a trivially copyable callable in
//! place and any other on the heap, in inline functions, of which the
//! linker keeps one copy. So the answer of `__is_trivially_copyable` for the
//! callables below is part of the ABI: the same for kiln, clang and g++ (but
//! `Plain`, where kiln follows the wording and g++, not clang), and the same
//! for two language standards. (A `const std::pair` member differs
//! between C++20 and C++23 in what assigns it: C++23 added assignment
//! operators that are `const` member functions.)
//!
//! Two units are built by two compilers or for two standards, each makes,
//! copies and calls function objects that the other made, in both link
//! orders. The parts with another compiler skip where it is not installed.
//!
//! The last test passes a class that can be neither copied nor moved by
//! value from one unit to the other. All its copy and move constructors are
//! deleted, so it is non-trivial for the purposes of calls (Itanium C++ ABI
//! 3.1.2) and passed by pointer, whether the member that deletes them is in
//! an anonymous struct or in a named one.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const HEADER: &str = r#"
#include <functional>
#include <utility>
extern "C" int printf(const char *, ...);
using F = std::function<int()>;
struct Assign {
  int i;
  Assign(int i) : i(i) {}
  Assign(const Assign &) = default;
  Assign &operator=(const Assign &o) { i = o.i; return *this; }
};
struct Pair { const std::pair<int, int> p; int operator()() const { return p.first; } };
struct Deleted {
  Assign a;
  Deleted(int i) : a(i) {}
  Deleted(const Deleted &) = default;
  Deleted &operator=(const Deleted &) = delete;
  int operator()() const { return a.i; }
};
inline auto closure(const Assign &x) { return [x] { return x.i; }; }
struct I { int i; };
struct Plain { const I e; int operator()() const { return e.i; } };
struct Scalar { const int i; int operator()() const { return i; } };
inline F make(int shape, int i) {
  switch (shape) {
  case 0: return Pair{{i, 0}};
  case 1: return Deleted(i);
  case 2: return closure(Assign(i));
  case 3: return Scalar{i};
#ifndef WITH_CLANG // trivially copyable by the wording, not for clang
  case 4: return Plain{{i}};
#endif
  }
  return [i] { return i; };
}
inline int use(const F &f) { F g = f, h; h = g; return g() + h(); }
F make_a(int, int); F make_b(int, int);
int use_a(const F &); int use_b(const F &);
"#;

const MAIN: &str = r#"
#include "f.h"
int main() {
  for (int s = 0; s < 6; ++s) {
    F x = make_a(s, 1), y = make_b(s, 10);
    int r = use_b(x) + use_a(y);
    x = y;
    printf("%d ", r + use_a(x) + use_b(x));
  }
  printf("\n");
}
"#;

const WANT: &str = "62 62 62 62 62 62 \n";

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

fn run(dir: &Path, prog: &Path, args: &[&str]) -> String {
    let o = Command::new(prog).args(args).current_dir(dir).output().unwrap();
    assert!(
        o.status.success(),
        "{} {args:?}: {}\n{}",
        prog.display(),
        o.status,
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

/// Builds unit `a` with `a`, unit `b` and the main program with `b` (each a
/// compiler and its arguments), links both orders and runs both programs.
fn pair(name: &str, a: (&Path, &[&str]), b: (&Path, &[&str]), extra: &[&str]) {
    let d = scratch::scratch(name);
    std::fs::write(d.join("f.h"), HEADER).unwrap();
    std::fs::write(d.join("m.cpp"), MAIN).unwrap();
    for u in ["a", "b"] {
        let text = format!(
            "#include \"f.h\"\nF make_{u}(int s, int i) {{ return make(s, i); }}\n\
             int use_{u}(const F &f) {{ return use(f); }}\n"
        );
        std::fs::write(d.join(format!("{u}.cpp")), text).unwrap();
    }
    for opt in ["-O0", "-O2"] {
        for (unit, (prog, args)) in [("a", a), ("b", b), ("m", b)] {
            let (src, obj) = (format!("{unit}.cpp"), format!("{unit}.o"));
            let mut all = vec!["-c", opt, src.as_str(), "-o", obj.as_str()];
            all.extend(args);
            all.extend(extra);
            run(&d, prog, &all);
        }
        for objs in [["a.o", "b.o"], ["b.o", "a.o"]] {
            run(&d, b.0, &["m.o", objs[0], objs[1], "-o", "x"]);
            let out = run(&d, &d.join("x"), &[]);
            assert_eq!(out, WANT, "{name} {opt} {objs:?}");
        }
    }
}

/// One kiln, two language standards.
#[test]
fn two_standards() {
    let k = kilnpp();
    pair("tc-objects-std", (&k, &["-std=c++20"]), (&k, &["-std=c++23"]), &[]);
}

/// kiln with clang of the level it follows, for the callables they agree on.
#[test]
fn with_clang() {
    let k = kilnpp();
    for (clang, level) in [("clang++-22", "-fclang-compat=22"), ("clang++-19", "-fclang-compat=19")]
    {
        if !have(clang) {
            eprintln!("skipped: no {clang}");
            continue;
        }
        let name = format!("tc-objects-{clang}");
        let c = Path::new(clang);
        pair(&name, (&k, &["-std=c++20", level]), (c, &["-std=c++20"]), &["-DWITH_CLANG"]);
    }
}

/// kiln with g++.
#[test]
fn with_gxx() {
    let k = kilnpp();
    let g = Path::new("g++");
    if !have("g++") {
        eprintln!("skipped: no g++");
        return;
    }
    pair("tc-objects-gxx", (&k, &["-std=c++20"]), (g, &["-std=c++20"]), &[]);
}

const VALUE_HEADER: &str = r#"
extern "C" int printf(const char *, ...);
struct T { int i; T(int i) : i(i) {} T(T &) = delete; };
struct Anon { struct { T m; }; };
struct Named { struct { T m; } n; };
int take_a(int, Anon, int, Named, int); int take_b(int, Anon, int, Named, int);
Anon anon_a(int); Anon anon_b(int); Named named_a(int); Named named_b(int);
int call_a(); int call_b();
"#;

/// Builds unit `a` with `a`, unit `b` and the main program with `b`. Each
/// unit passes the results of the other's functions to the other.
fn by_value(name: &str, a: (&Path, &[&str]), b: (&Path, &[&str])) {
    let d = scratch::scratch(name);
    std::fs::write(d.join("v.h"), VALUE_HEADER).unwrap();
    for (u, o) in [("a", "b"), ("b", "a")] {
        let text = format!(
            "#include \"v.h\"\n\
             int take_{u}(int p, Anon x, int q, Named y, int r) {{\n\
             return p + 10 * x.m.i + 100 * q + 1000 * y.n.m.i + 10000 * r; }}\n\
             Anon anon_{u}(int i) {{ return Anon{{{{T(i)}}}}; }}\n\
             Named named_{u}(int i) {{ return Named{{{{T(i)}}}}; }}\n\
             int call_{u}() {{ return take_{o}(1, anon_{o}(2), 3, named_{o}(4), 5); }}\n"
        );
        std::fs::write(d.join(format!("{u}.cpp")), text).unwrap();
    }
    let main = "#include \"v.h\"\nint main() { printf(\"%d %d\\n\", call_a(), call_b()); }\n";
    std::fs::write(d.join("m.cpp"), main).unwrap();
    for opt in ["-O0", "-O2"] {
        for (unit, (prog, args)) in [("a", a), ("b", b), ("m", b)] {
            let (src, obj) = (format!("{unit}.cpp"), format!("{unit}.o"));
            let mut all = vec!["-c", opt, src.as_str(), "-o", obj.as_str()];
            all.extend(args);
            run(&d, prog, &all);
        }
        run(&d, b.0, &["m.o", "a.o", "b.o", "-o", "x"]);
        assert_eq!(run(&d, &d.join("x"), &[]), "54321 54321\n", "{name} {opt}");
    }
}

/// A class that cannot be copied or moved, by value between kiln and clang.
#[test]
fn uncopyable_by_value() {
    let k = kilnpp();
    by_value("tc-objects-value", (&k, &["-std=c++20"]), (&k, &["-std=c++23"]));
    for (clang, level) in [("clang++-22", "-fclang-compat=22"), ("clang++-19", "-fclang-compat=19")]
    {
        if !have(clang) {
            eprintln!("skipped: no {clang}");
            continue;
        }
        let name = format!("tc-objects-value-{clang}");
        by_value(&name, (&k, &["-std=c++20", level]), (Path::new(clang), &["-std=c++20"]));
    }
}
