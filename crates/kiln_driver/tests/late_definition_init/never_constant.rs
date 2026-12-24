//! A `constexpr` function that reads a variable whose verdict is "not
//! constant" is never constant (WP-5804): the check for that
//! (`-Winvalid-constexpr`, an error by default before C++23) reports it as
//! clang does, and nothing else about the program changes with the option,
//! the kind of header or the standard.

use std::path::Path;

use super::final_verdict::{LEVELS, exit, kiln, ok};
use super::{FACTS, scratch};

const HEADER: &str = "extern const int v;\ninline const int m = v + 1;\n\
                      constexpr int h() { return m; }\nextern const int v = 4;\n";
const USER: &str = "int run() { return 7; }\nint k = __builtin_constant_p(m) ? 6 : run();\n\
                    int main() { return k; }\n";
/// clang 19's and 22's words, after the line that names the including file.
const REPORT: &str = "\
inc/h.h:3:15: error: constexpr function never produces a constant expression [-Winvalid-constexpr]
    3 | constexpr int h() { return m; }
      |               ^
inc/h.h:3:28: note: initializer of 'm' is not a constant expression
    3 | constexpr int h() { return m; }
      |                            ^
inc/h.h:2:18: note: declared here
    2 | inline const int m = v + 1;
      |                  ^
1 error generated.
";

fn files(name: &str) -> scratch::ScratchDir {
    let dir = scratch::scratch(name);
    let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    std::fs::create_dir_all(dir.join("inc")).unwrap();
    w("inc/h.h", HEADER);
    w("w.h", "#include <h.h>\n");
    w("use.cpp", USER);
    w("text.cpp", &format!("#include <h.h>\n{USER}"));
    w("import.cpp", &format!("import M;\n{USER}"));
    w(
        "M.cppm",
        "module;\n#include <h.h>\nexport module M;\nexport using ::m;\nexport using ::h;\n",
    );
    dir
}

/// The program is accepted without a word, from text, a precompiled header
/// and (from C++20, which has them) a module, and `k` is started: 7. clang accepts it too, with 6
/// (docs/status/deviations.md).
fn silent_and_seven(dir: &Path, base: &[&str]) {
    let silent = |args: &[&str]| {
        let (out, err) = ok(dir, &[base, args].concat());
        assert_eq!((out.as_str(), err.as_str()), ("", ""), "{base:?} {args:?}");
    };
    silent(&["-fsyntax-only", "text.cpp"]);
    silent(&["-x", "c++-header", "w.h", "-o", "w.pch"]);
    let mut programs = vec![&["text.cpp"][..], &["-include-pch", "w.pch", "use.cpp"]];
    if !base.contains(&"-std=c++17") {
        silent(&["--precompile", "M.cppm", "-o", "M.pcm"]);
        programs.push(&["-fmodule-file=M=M.pcm", "import.cpp", "M.pcm"]);
    }
    for args in programs {
        silent(&[args, &["-o", "a.exe"]].concat());
        assert_eq!(exit(dir, &[base, args].concat()), 7, "{base:?} {args:?}");
    }
    let dump = [base, &[FACTS, "-fdump-ast", "-fsyntax-only", "text.cpp"]].concat();
    let (ast, _) = ok(dir, &dump);
    let k = ast.lines().find(|l| l.contains(" k 'int'")).unwrap();
    assert!(k.contains(" static-init=dynamic"), "{base:?}: {k}");
}

#[test]
fn reported_where_clang_reports_it() {
    let dir = files("never_constant_error");
    for level in LEVELS {
        for std in ["-std=c++17", "-std=c++20"] {
            let base = [std, level, "-Iinc"];
            for (first, args) in [
                ("text.cpp:1", &["-fsyntax-only", "text.cpp"][..]),
                ("w.h:1", &["-x", "c++-header", "w.h", "-o", "w.pch"]),
            ] {
                let o = kiln(&dir, &[&base, args].concat());
                assert_eq!(o.status.code(), Some(1), "{base:?} {args:?}");
                let want = format!("In file included from {first}:\n{REPORT}");
                assert_eq!(String::from_utf8_lossy(&o.stderr), want, "{base:?} {args:?}");
            }
        }
        let o =
            kiln(&dir, &["-std=c++20", level, "-Iinc", "--precompile", "M.cppm", "-o", "M.pcm"]);
        assert_eq!(o.status.code(), Some(1), "{level}");
        let want = format!("In file included from M.cppm:2:\n{REPORT}");
        assert_eq!(String::from_utf8_lossy(&o.stderr), want, "{level}");
        // Asked for, at a level where it is off: a warning.
        let on = ["-std=c++23", level, "-Iinc", "-Winvalid-constexpr", "-fsyntax-only", "text.cpp"];
        let err = String::from_utf8_lossy(&kiln(&dir, &on).stderr).into_owned();
        assert!(err.contains("never produces a constant expression"), "{level}: {err}");
    }
}

#[test]
fn silent_elsewhere_and_the_verdict_is_the_same() {
    std::thread::scope(|s| {
        for level in LEVELS {
            for (name, options) in [
                ("system20", &["-std=c++20", "-isystem", "inc"][..]),
                ("system17", &["-std=c++17", "-isystem", "inc"]),
                ("off20", &["-std=c++20", "-Iinc", "-Wno-invalid-constexpr"]),
                ("off17", &["-std=c++17", "-Iinc", "-Wno-invalid-constexpr"]),
                // P2448: no function is ill-formed for it, and no option is given.
                ("cxx23", &["-std=c++23", "-Iinc"]),
                ("cxx26", &["-std=c++26", "-Iinc"]),
                ("system23", &["-std=c++23", "-isystem", "inc"]),
                ("off23", &["-std=c++23", "-Iinc", "-Wno-invalid-constexpr"]),
            ] {
                s.spawn(move || {
                    let dir = files(&format!("never_constant_{name}{level}"));
                    silent_and_seven(&dir, &[&[level], options].concat());
                });
            }
        }
    });
}
