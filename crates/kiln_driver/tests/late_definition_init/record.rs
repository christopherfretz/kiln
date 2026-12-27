//! What pins the record of a verdict (spec/ast.md §25.1, §25.5, WP-5804):
//! small programs that each one part of the rule decides.

use std::path::Path;

use super::final_verdict::{LEVELS, exit, kiln, ok};
use super::{data, scratch};

/// The code of `text` at `level`.
fn ir(dir: &Path, level: &str, options: &[&str], text: &str) -> String {
    std::fs::write(dir.join("a.cpp"), text).unwrap();
    let base = ["-std=c++26", "-w", level, "-S", "-emit-llvm", "-o", "-", "a.cpp"];
    ok(dir, &[&base, options].concat()).0
}

/// An automatic reference, object, and a reference that is not constant only
/// because of what clang notes. The last keeps its value; the others have
/// none, whatever is defined later.
#[test]
fn an_automatic_variable_is_settled_at_its_declaration() {
    let dir = scratch::scratch("record_automatic");
    let text = "extern const int v;\nconstexpr const int &fr();\n\
        constexpr int c0 = 3, c1 = 9;\n\
        int a1() { const int &r = fr(); return __builtin_constant_p(r) ? 6 : 7; }\n\
        int a2() { const int n = v + 1; return __builtin_constant_p(n) ? 6 : 7; }\n\
        int a3() { const int &r = (1.0 / 0.0 > 0) ? c0 : c1; return __builtin_constant_p(r) ? r : 7; }\n\
        extern const int v = 4;\nconstexpr int g0 = 3;\nconstexpr const int &fr() { return g0; }\n\
        int main() { return a1() * 16 + a2() * 1 + a3() * 64 - 64 * 3; }\n";
    std::fs::write(dir.join("a.cpp"), text).unwrap();
    for level in LEVELS {
        assert_eq!(exit(&dir, &["-std=c++20", "-w", level, "a.cpp"]), 7 * 16 + 7, "{level}");
    }
}

/// An inline variable of an unnamed namespace is this unit's alone: started.
/// A static local of a weak function is not: data, as in clang.
#[test]
fn what_other_object_files_define() {
    let dir = scratch::scratch("record_shared");
    let unnamed = "namespace { extern const int v; }\nnamespace { inline int m = v + 1; }\n\
                   namespace { extern const int v = 4; }\nconst void *u = &m;\n";
    let weak = "namespace N { extern const int v;\n\
                __attribute__((weak)) int &w() { static int m = v + 1; return m; }\n\
                extern const int v = 4; }\n";
    for level in LEVELS {
        let got = data(&ir(&dir, level, &[], unnamed));
        assert!(got.contains("1mE=global i32 0") && got.contains("init 1"), "{level}: {got}");
        let got = data(&ir(&dir, level, &[], weak));
        assert!(got.contains("1m=global i32 5") && got.contains("guard 0"), "{level}: {got}");
    }
}

/// The note that a definition came too late is no advice for an importer:
/// the order is the module's.
#[test]
fn an_importer_is_not_told_that_a_definition_came_late() {
    let dir = scratch::scratch("record_importer_note");
    let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    w(
        "b.cppm",
        "export module b;\nextern \"C++\" extern const int v;\n\
         export inline const int n = v + 1;\nextern \"C++\" const int v = 4;\n",
    );
    w("a.cpp", "import b;\nstatic_assert(n == 5);\n");
    for level in LEVELS {
        ok(&dir, &["-std=c++20", level, "--precompile", "b.cppm", "-o", "b.pcm"]);
        let o =
            kiln(&dir, &["-std=c++20", level, "-fmodule-file=b=b.pcm", "-fsyntax-only", "a.cpp"]);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains("static assertion expression is not an integral constant"), "{err}");
        assert!(!err.contains("was defined only after"), "{level}: {err}");
    }
}

/// A function that reads `n` is never constant, before the definition of `v`
/// and after it: the note that names the late definition changes nothing. A
/// limitation of kiln beside it still does.
#[test]
fn never_constant_after_the_definition_too() {
    let dir = scratch::scratch("record_never_constant");
    let text = "extern const int v;\nstatic const int n = v + 1;\nconstexpr int h1() { return n; }\n\
                extern const int v = 4;\nconstexpr int h2() { return n; }\n";
    std::fs::write(dir.join("a.cpp"), text).unwrap();
    for level in LEVELS {
        let o = kiln(&dir, &["-std=c++20", level, "-fsyntax-only", "a.cpp"]);
        let err = String::from_utf8_lossy(&o.stderr);
        for at in ["a.cpp:3:15", "a.cpp:5:15"] {
            let want = format!("{at}: error: constexpr function never produces a constant");
            assert!(err.contains(&want), "{level} {at}: {err}");
        }
        assert_eq!(o.status.code(), Some(1), "{level}");
    }
}

/// A refused host call that ends a trial inside the evaluation does not end
/// the evaluation: `n` stops at `v`, and that is a verdict (spec/host-calls.md
/// §4). One that ends the evaluation itself leaves none.
#[test]
fn a_host_call_refused_in_a_trial_is_no_exception() {
    let dir = scratch::scratch("record_host_call");
    let text = |init: &str| {
        format!(
            "constexpr unsigned hy(unsigned op) {{ if consteval {{\n\
             return __builtin_kiln_host_call(op, nullptr, 0, nullptr, 0, nullptr, 0, nullptr, 0);\n\
             }} else {{ return 9; }} }}\nint run();\nextern const int v;\n\
             int f() {{ const int n = {init}; return n + 10; }}\n\
             extern const int v = 4;\n"
        )
    };
    for level in LEVELS {
        for (init, value) in [
            // Folded there, where `if consteval` is false.
            ("(__builtin_constant_p(hy(0)) ? 0 : v)", Some(10)),
            ("__builtin_constant_p(hy(0)) + v", None),
            ("(__builtin_constant_p(run()) ? 0 : v)", None),
        ] {
            let got = ir(&dir, level, &["-fkiln-host-call-test-handler"], &text(init));
            let ret = got.lines().find(|l| l.contains(" ret i32 ")).unwrap().trim();
            match value {
                Some(n) => assert_eq!(ret, format!("ret i32 {n}"), "{level} {init}"),
                None => assert!(ret.starts_with("ret i32 %"), "{level} {init}: {ret}"),
            }
        }
    }
}

/// An initializer that casts an out-of-range value to an enumeration is no
/// constant at level 22, as in clang 22: a lambda has to capture the variable,
/// and a function that reads it is never constant.
#[test]
fn an_out_of_range_enumerator_is_no_constant_at_22() {
    let dir = scratch::scratch("record_enumerator");
    let text = "enum E { a = 1, b = 2 };\nint g() { const E m = (E)9; return [] { return (int)m; }(); }\n\
                static const E m = (E)9;\nconstexpr E h() { return m; }\n";
    std::fs::write(dir.join("a.cpp"), text).unwrap();
    for (level, rejected) in LEVELS.into_iter().zip([true, false]) {
        let o = kiln(&dir, &["-std=c++20", level, "-fsyntax-only", "a.cpp"]);
        let err = String::from_utf8_lossy(&o.stderr);
        for message in ["cannot be implicitly captured", "never produces a constant expression"] {
            assert_eq!(err.contains(message), rejected, "{level} {message}: {err}");
        }
    }
}

const IMAGE: [&str; 2] = ["-fkiln-bmi-kind=2", "-fkiln-bmi-image"];

/// What `u` starts as in a program that imports `module`, from the module
/// file without an image and with the option for one, and whether the second
/// module file got an image.
fn from_module(dir: &Path, level: &str, module: &str, user: &str) -> ([String; 2], bool) {
    std::fs::write(dir.join("m.cppm"), module).unwrap();
    std::fs::write(dir.join("i.cpp"), format!("import m;\n{user}")).unwrap();
    let base = ["-std=c++20", "-w", "-v", level];
    let mut image = false;
    let got = [&[][..], &IMAGE].map(|options| {
        let write = ["--precompile", "m.cppm", "-o", "m.pcm"];
        let (_, err) = ok(dir, &[&base, options, &write].concat());
        image = err.contains("with a declaration image");
        let read = ["-fmodule-file=m=m.pcm", "-S", "-emit-llvm", "-o", "-", "i.cpp"];
        let (ir, _) = ok(dir, &[&base, options, &read].concat());
        data(&ir).split("; ").filter(|v| v.starts_with("u=")).collect::<String>()
    });
    (got, image)
}

/// A variable that the module instantiated: the importer instantiates it
/// again, so a module where that could give another verdict has no image. One
/// where it cannot keeps it.
#[test]
fn an_instantiation_whose_verdict_could_change_has_no_image() {
    let dir = scratch::scratch("record_image_instantiation");
    let module = |body: &str| {
        format!(
            "module;\nexport module m;\nexport {{\nextern \"C++\" extern const int v;\n{body}\n\
             extern \"C++\" const int v = 4;\n}}\n"
        )
    };
    let user = "int run();\nint u = __builtin_constant_p(X) ? X : run();\n";
    for (body, x, started, image) in [
        (
            "template <class T> const int m = v + 1;\ninline int r() { return m<int>; }",
            "m<int>",
            0,
            false,
        ),
        (
            "template <class T> const int m = __builtin_constant_p(v) ? 1 : 3;\n\
             inline int r() { return m<int>; }",
            "m<int>",
            3,
            false,
        ),
        (
            "template <class T> struct C { static inline const int m = v + 1; };\n\
             inline int r() { return C<int>::m; }",
            "C<int>::m",
            0,
            false,
        ),
        (
            "template <class T> const int m = 5;\ninline int r() { return m<int>; }",
            "m<int>",
            5,
            true,
        ),
        (
            "constexpr int f(int x) { return x + 1; }\n\
             template <class T> const int m = f(sizeof(T));\ninline int r() { return m<int>; }",
            "m<int>",
            5,
            true,
        ),
        (
            "template <class T> constexpr int f(T);\n\
             template <class T> const int m = f(T());\ninline int r() { return m<int>; }\n\
             template <class T> constexpr int f(T) { return 5; }",
            "m<int>",
            0,
            false,
        ),
        (
            "template <class T> extern const int n;\n\
             template <class T> const int m = n<T> + 1;\ninline int r() { return m<int>; }\n\
             template <class T> const int n = 4;",
            "m<int>",
            0,
            false,
        ),
        // Their implicit copy constructors have no definition in the module.
        (
            "struct P { int a = 5; };\ntemplate <class T> constexpr P m{};\n\
             inline int r() { return m<int>.a; }",
            "m<int>.a",
            5,
            true,
        ),
        (
            "template <class T> struct W { T a; constexpr W(T x) : a(x) {} };\n\
             template <class T> constexpr W<T> m(T(5));\ninline int r() { return m<int>.a; }",
            "m<int>.a",
            5,
            true,
        ),
    ] {
        for level in LEVELS {
            let (got, has) = from_module(&dir, level, &module(body), &user.replace('X', x));
            let want = format!("u=global i32 {started}");
            assert_eq!(got, [want.clone(), want], "{level}: {body}");
            assert_eq!(has, image, "{level}: {body}");
        }
    }
}

/// An image does not hold a `_Complex` or vector constant. The importer
/// evaluates it again, so a module where that could give another value has no
/// image. (Other constants the image does not hold: WP-5857.)
#[test]
fn a_complex_or_vector_constant_whose_value_could_change_has_no_image() {
    let dir = scratch::scratch("record_image_complex");
    for (decl, x, want, image) in [
        ("inline const _Complex double m = {@, 2.};", "(int)__real__ m", 3, false),
        ("inline const V m = {@, 2, 3, 4};", "m[0]", 3, false),
        ("inline const _Complex double m = {3., 2.};", "(int)__real__ m", 3, true),
        ("inline const V m = {3, 2, 3, 4};", "m[0]", 3, true),
    ] {
        let decl = decl.replace('@', "__builtin_constant_p(v) ? 1 : 3");
        let module = format!(
            "module;\nexport module m;\nexport {{\nextern \"C++\" extern const int v;\n\
             typedef int V __attribute__((vector_size(16)));\n{decl}\n}}\n"
        );
        let user = format!("extern \"C++\" const int v = 4;\nint u = {x};\n");
        for level in LEVELS {
            let (got, has) = from_module(&dir, level, &module, &user);
            // An element of a vector is no constant at level 19: `u` is started.
            let want = if level == LEVELS[1] && x == "m[0]" { 0 } else { want };
            let want = format!("u=global i32 {want}");
            assert_eq!(got, [want.clone(), want], "{level}: {decl}");
            assert_eq!(has, image, "{level}: {decl}");
        }
    }
}

/// Open (WP-5857), on main too: an image does not hold a pointer or a
/// reference either, and its importer sees the definition of `v` after the
/// import. `y` is right in every row; `x` is pinned as it is today.
#[test]
fn a_pointer_from_an_image_is_evaluated_again() {
    let dir = scratch::scratch("record_image_pointer");
    for (decl, x, right, image) in [
        (
            "inline const int *const m = @ ? &x : &y;",
            "const int *u = m;",
            "ptr @_ZW1m1y",
            "ptr @_ZW1m1x",
        ),
        ("inline const int &m = @ ? x : y;", "const int *u = &m;", "ptr @_ZW1m1y", "ptr @_ZW1m1x"),
        (
            "struct S { int a, b; }; inline constexpr int S::*m = @ ? &S::a : &S::b;",
            "int S::*u = m;",
            "i64 4",
            "i64 0",
        ),
    ] {
        let decl = decl.replace('@', "__builtin_constant_p(v)");
        let module = format!(
            "module;\nexport module m;\nexport {{\nextern \"C++\" extern const int v;\n\
             inline int x = 1, y = 2;\n{decl}\n}}\n"
        );
        let user = format!("extern \"C++\" const int v = 4;\n{x}\n");
        for level in LEVELS {
            let (got, has) = from_module(&dir, level, &module, &user);
            let want = [right, image].map(|v| format!("u=global {v}"));
            assert_eq!(got, want, "{level}: {decl}");
            assert!(has, "{level}: {decl}");
        }
    }
}

#[test]
fn an_instantiation_that_needs_an_undefined_function_has_no_image() {
    let dir = scratch::scratch("record_image_no_definition");
    let module = "export module m;\nexport { constexpr int f();\n\
        template<class T> const int x = f(); inline int r() { return x<int>; } }\n";
    for level in LEVELS {
        let (got, has) = from_module(&dir, level, module, "int u = x<int>;\n");
        assert_eq!(got, ["u=global i32 0", "u=global i32 0"], "{level}");
        assert!(!has, "{level}");
    }
}

#[test]
fn a_holding_object_is_initialized_by_the_start() {
    let dir = scratch::scratch("record_holding_object");
    let text = include_str!("sb08_tuple_static_local.cpp").replace("int g()", "inline int g()");
    for level in LEVELS {
        let out = ir(&dir, level, &[], &text);
        assert!(out.contains("@_ZGRZ1gvE1x_ = linkonce_odr global i32 0,"), "{level}: {out}");
        assert!(
            out.lines().any(|l| l.contains("store i32") && l.contains("ptr @_ZGRZ1gvE1x_")),
            "{out}"
        );
    }
}

#[test]
fn a_shared_start_checks_each_value_before_storing_at_o2() {
    let dir = scratch::scratch("record_shared_start");
    let src = r#"namespace N {
namespace { extern const int v; }
struct S { char c; double x; const int *p; };
inline int one = 1;
inline const S &m = {'a', double(v + 1), &one};
struct D {int n; constexpr D(int x):n(x){} ~D(){}};
inline const D d = D(v+1);
int Q(){ return m.x + d.n; }
namespace {extern const int v = 4;}
}"#;
    for level in LEVELS {
        for target in ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-linux-gnu"] {
            let out = ir(&dir, level, &[target, "-O2"], src);
            assert!(
                out.lines().any(|l| l.starts_with("@_ZGRN1N1mE_ = ") && l.contains(" global ")),
                "{out}"
            );
            assert_eq!(out.matches("load volatile ").count(), 4, "{out}");
            for (ty, value) in
                [("i8", "97"), ("i64", "4617315517961601024"), ("ptr", "@_ZN1N3oneE"), ("i32", "5")]
            {
                let (_, body) = out
                    .split_once(&format!("load volatile {ty},"))
                    .unwrap_or_else(|| panic!("{out}"));
                let (before, _) = body
                    .split_once(&format!("store volatile {ty} {value},"))
                    .unwrap_or_else(|| panic!("{out}"));
                assert!(
                    before.contains(&format!("icmp eq {ty} ")) && before.contains("br i1 "),
                    "{out}"
                );
            }
        }
    }
}

/// A different value in writable storage can be a change that an earlier
/// initializer made. Binding the reference must not write the initial value.
#[test]
fn a_changeable_temporary_has_data_without_a_storing_start() {
    let dir = scratch::scratch("record_changeable");
    let src = r"namespace N {
namespace { extern const int v; }
struct M { mutable int n; };
inline const M &m = {v + 1};
inline int &&r = v + 1;
int read() { return m.n + r; }
namespace { extern const int v = 4; }
}";
    for level in LEVELS {
        for target in ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-linux-gnu"] {
            let out = ir(&dir, level, &[target, "-O2"], src);
            for name in ["@_ZGRN1N1mE_", "@_ZGRN1N1rE_"] {
                assert!(
                    out.lines().any(|line| line.starts_with(name)
                        && line.contains(" global ")
                        && line.contains("i32 5")),
                    "{out}"
                );
                assert!(
                    !out.lines()
                        .any(|line| line.contains("store ")
                            && line.contains(&format!(", ptr {name}"))),
                    "{out}"
                );
            }
        }
    }
}
