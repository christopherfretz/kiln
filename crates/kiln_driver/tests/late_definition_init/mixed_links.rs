//! Two object files that define the same variable, one by kiln and one by the
//! clang of the level (spec/ast.md §25.1, WP-5804): whichever the linker
//! keeps, both read the value. The initializer needs something defined only
//! after the variable, and `v` is each unit's own, so nothing else tells the
//! two objects apart.

use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::final_verdict::{LEVELS, kiln, ok};
use super::scratch;

const LEVEL_CLANG: [(&str, &str); 2] = [(LEVELS[0], "clang++-22"), (LEVELS[1], "clang++-19")];
const V: &str = "namespace { extern const int v; }\n";
const V4: &str = "\nnamespace { extern const int v = 4; }\n";

/// The name, the declarations between those of `v`, and the expression that
/// both units read. It is 5.
const FORMS: [(&str, &str, &str); 52] = [
    // An element of an array completed later: started, as in clang.
    ("element_local", "inline int &g() { static int m = w[1]; return m; }", "g()"),
    ("element_inline", "inline int m = w[1];", "m"),
    ("element_thread_local", "inline thread_local int m = w[1];", "m"),
    // A read before the definition of `v` makes clang start the variable, and
    // where it does not clang has data. Which reads do depends on much.
    ("thread_read", "inline thread_local const int m = v + 1; static int q = m;", "m"),
    ("thread_condition", "inline thread_local const int m = v + 1; static int q = m ? 1 : 2;", "m"),
    ("thread_in_function", "inline thread_local const int m = v + 1; int Q() { return m; }", "m"),
    (
        "thread_in_inline",
        "inline thread_local const int m = v + 1; inline int q() { return m; }",
        "m",
    ),
    (
        "thread_address",
        "inline thread_local const int m = v + 1; inline const int *q() { return &m; }",
        "m",
    ),
    ("thread_size", "inline thread_local const int m = v + 1; static int q = sizeof(m);", "m"),
    (
        "thread_discarded",
        "inline thread_local const int m = v + 1; inline void q() { (void)m; }",
        "m",
    ),
    ("thread_unread", "inline thread_local const int m = v + 1;", "m"),
    ("thread_variable", "inline thread_local int m = v + 1;", "m"),
    (
        "thread_pointer",
        "inline int a[9]; inline thread_local int *const m = a + v; static int *q = m;",
        "int(m - a) + 1",
    ),
    (
        "thread_member",
        "struct C { static inline thread_local const int m = v + 1; }; static int q = C::m + 1;",
        "C::m",
    ),
    (
        "thread_template_member",
        "template <class T> struct C { static thread_local const int m; };\n\
         template <class T> thread_local const int C<T>::m = v + 1; static int q = C<int>::m;",
        "C<int>::m",
    ),
    (
        "thread_template",
        "template <class T> thread_local const int m = v + 1; static int q = m<int>;",
        "m<int>",
    ),
    (
        "thread_class",
        "struct P { int n; constexpr P(int x) : n(x) {} };\n\
         inline thread_local const P m = P(v + 1); static int q = m.n;",
        "m.n",
    ),
    // A call without side effects is data in clang, one with them starts.
    ("call_builtin", "inline thread_local int m = v + __builtin_constant_p(v);", "m"),
    ("call_expect", "inline thread_local int m = __builtin_expect(v, 4) + 1;", "m"),
    (
        "call_const",
        "__attribute__((const)) constexpr int c(int x) { return x + 1; }\n\
         inline thread_local int m = c(v);",
        "m",
    ),
    (
        "call_pure",
        "__attribute__((pure)) constexpr int c(int x) { return x + 1; }\n\
         inline thread_local int m = c(v);",
        "m",
    ),
    (
        "call_pure_argument",
        "static int n; __attribute__((pure)) constexpr int c(int x) { return x + 1; }\n\
         inline thread_local int m = c(v + n++);",
        "m",
    ),
    ("call", "constexpr int c(int x) { return x + 1; }\ninline thread_local int m = c(v);", "m"),
    // A reference is folded where clang emits it too.
    (
        "reference",
        "inline int a[2] = {5, 6};\n__attribute__((always_inline)) inline int &g() {\n\
         static int &m = a[v - 4]; return m; }",
        "g()",
    ),
    ("reference_thread", "inline int a[2] = {5, 6}; inline thread_local int &m = a[v - 4];", "m"),
    // A static local: each function that uses it can come from either object.
    ("local", "inline int g() { static const int m = v + 1; return m + 1; }", "g() - 1"),
    ("local_variable", "inline int g() { static int m = v + 1; return m + 1; }", "g() - 1"),
    (
        "local_pointer",
        "inline int a[9]; inline int g() { static int *const m = a + v; return int(m - a); }",
        "g() + 1",
    ),
    (
        "local_thread",
        "inline int g() { static thread_local const int m = v + 1; return m + 1; }",
        "g() - 1",
    ),
    (
        "local_in_loop",
        "inline int g() { int r = 0; for (int i = 0; i < 3; ++i) { static const int m = v + 1; r = m + 1; } return r; }",
        "g() - 1",
    ),
    (
        "local_member",
        "struct S { int g() { static const int m = v + 1; return m + 1; } };",
        "S().g() - 1",
    ),
    (
        "local_constructor",
        "struct S { int n; S() { static const int m = v + 1; n = m + 1; } };\n\
         struct T : virtual S { T() { static const int m = v + 1; n += m + 1; } };",
        "T().n - 7",
    ),
    (
        "local_template",
        "template <class T> int g() { static const T m = v + 1; return m + 1; }",
        "g<int>() - 1",
    ),
    (
        "local_template_member",
        "template <class T> struct S { int g() { static const int m = v + 1; return m + 1; } };",
        "S<int>().g() - 1",
    ),
    (
        "local_explicit",
        "template <class T> int g() { static const int m = v + 1; return m + 1; }\n\
         template int g<int>();",
        "g<int>() - 1",
    ),
    (
        "local_lambda",
        "inline int g() { return [] { static const int m = v + 1; return m + 1; }(); }",
        "g() - 1",
    ),
    (
        "local_generic_lambda",
        "inline int g() { return [](auto x) { static const int m = v + 1; return m + x; }(1); }",
        "g() - 1",
    ),
    (
        "local_read_in_lambda",
        "inline int g() { static const int m = v + 1; return [] { return m + 1; }(); }",
        "g() - 1",
    ),
    ("local_reference", "inline int g() { static const int &m = v + 1; return m + 1; }", "g() - 1"),
    (
        "local_class",
        "struct P { int n; constexpr P(int x) : n(x) {} };\n\
         inline int g() { static const P m = P(v + 1); return m.n + 1; }",
        "g() - 1",
    ),
    (
        "local_destructor",
        "struct P { int n; constexpr P(int x) : n(x) {} ~P() {} };\n\
         inline int g() { static const P m = P(v + 1); return m.n + 1; }",
        "g() - 1",
    ),
    (
        "local_thread_destructor",
        "struct P { int n; constexpr P(int x) : n(x) {} ~P() {} };\n\
         inline int g() { static thread_local const P m = P(v + 1); return m.n + 1; }",
        "g() - 1",
    ),
    (
        "inline_class",
        "struct P { int n; constexpr P(int x) : n(x) {} };\n\
         inline const P m = P(v + 1); inline int q() { return m.n + 1; }",
        "m.n",
    ),
    (
        "inline_destructor",
        "struct P { int n; constexpr P(int x) : n(x) {} ~P() {} };\n\
         inline const P m = P(v + 1); inline int q() { return m.n + 1; }",
        "m.n",
    ),
    // A GNU `weak` variable has no comdat: both starts stay in the program. It
    // has data in a namespace, whose end is where it is folded; at file scope
    // it is started.
    (
        "weak_at_file_scope",
        "__attribute__((weak)) extern const int m = v + 1; inline int q() { return m + 1; }",
        "m",
    ),
    (
        "weak",
        "namespace N { namespace { extern const int v; }\n\
         __attribute__((weak)) extern const int m = v + 1; inline int q() { return m + 1; }\n\
         namespace { extern const int v = 4; } }",
        "N::m",
    ),
    (
        "weak_variable",
        "namespace N { namespace { extern const int v; }\n\
         __attribute__((weak)) int m = v + 1; inline int q() { return m + 1; }\n\
         namespace { extern const int v = 4; } }",
        "N::m",
    ),
    (
        "weak_thread",
        "namespace N { namespace { extern const int v; }\n\
         __attribute__((weak)) extern thread_local const int m = v + 1; inline int q() { return m + 1; }\n\
         namespace { extern const int v = 4; } }",
        "N::m",
    ),
    (
        "weak_thread_class",
        "namespace N { namespace { extern const int v; }\n\
         struct P { int n; constexpr P(int x) : n(x) {} ~P() {} };\n\
         __attribute__((weak)) extern thread_local const P m = P(v + 1);\n\
         inline int q() { return m.n + 1; }\n\
         namespace { extern const int v = 4; } }",
        "N::m.n",
    ),
    (
        "weak_reference",
        "namespace N { namespace { extern const int v; }\n\
         inline int a[2] = {5, 6}; __attribute__((weak)) int &m = a[v - 4]; inline int q() { return m + 1; }\n\
         namespace { extern const int v = 4; } }",
        "N::m",
    ),
    (
        "inline_in_namespace",
        "namespace N { namespace { extern const int v; }\n\
         inline const int m = v + 1; inline int q() { return m + 1; }\n\
         namespace { extern const int v = 4; } }",
        "N::m",
    ),
    (
        "local_in_namespace",
        "namespace N { namespace { extern const int v; }\n\
         inline int g() { static const int m = v + 1; return m + 1; }\n\
         namespace { extern const int v = 4; } }",
        "N::g() - 1",
    ),
];

/// Runs `compiler` in `dir`; `None` where there is no such compiler.
fn run(dir: &Path, compiler: &str, args: &[&str]) -> Option<()> {
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let exe = if compiler == "kiln++" { &kiln } else { Path::new(compiler) };
    let o = Command::new(exe).current_dir(dir).args(args).output().ok()?;
    assert!(o.status.success(), "{compiler} {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    Some(())
}

const MAIN: &str = "extern \"C\" int printf(const char *, ...);\nint one();\nint two();\n\
    int main() { int a = one(); printf(\"%d %d\\n\", a, two()); }\n";

fn write_units(dir: &Path, header: &str, read: &str) {
    let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    w("h.h", header);
    w("one.cpp", &format!("#define Q q1\n#include \"h.h\"\nint one() {{ return {read}; }}\n"));
    w("two.cpp", &format!("#define Q q2\n#include \"h.h\"\nint two() {{ return {read}; }}\n"));
}

/// What the program of `objects` prints, linked in this order; a crash is
/// text too.
fn printed(dir: &Path, objects: &[&str]) -> String {
    run(dir, "kiln++", &[objects, &["-o", "a.exe"]].concat()).unwrap();
    let o = Command::new(dir.join("a.exe")).output().unwrap();
    if o.status.success() {
        String::from_utf8(o.stdout).unwrap().trim_end().to_owned()
    } else {
        format!("{}", o.status)
    }
}

/// `one` by kiln and `two` by clang, in both link orders, with the same
/// optimization level and with different ones: at -O2 a unit has its own copy
/// of an inline function's body, and its variable can be gone.
#[test]
fn both_objects_read_the_value() {
    let mut wrong = Vec::new();
    for (name, form, read) in FORMS {
        let dir = scratch::scratch(&format!("mixed_links_{name}"));
        let w = if name.starts_with("element") {
            (
                "namespace { extern const int w[]; }\n",
                "\nnamespace { extern const int w[] = {4, 5}; }\n",
            )
        } else {
            (V, V4)
        };
        write_units(&dir, &format!("{}{form}{}", w.0, w.1), read);
        std::fs::write(dir.join("main.cpp"), MAIN).unwrap();
        run(&dir, "kiln++", &["-c", "main.cpp", "-o", "main.o"]).unwrap();
        for (level, clang) in LEVEL_CLANG {
            let mut have_clang = true;
            for o in ["-O0", "-O2"] {
                let flags = ["-std=c++20", "-w", o, "-c"];
                let (k, c) = (format!("k{o}.o"), format!("c{o}.o"));
                run(&dir, "kiln++", &[&flags[..], &[level, "one.cpp", "-o", k.as_str()]].concat());
                have_clang &=
                    run(&dir, clang, &[&flags[..], &["two.cpp", "-o", c.as_str()]].concat())
                        .is_some();
            }
            if !have_clang {
                eprintln!("skipping: {clang} not found");
                continue;
            }
            for k in ["k-O0.o", "k-O2.o"] {
                for c in ["c-O0.o", "c-O2.o"] {
                    for order in [["main.o", k, c], ["main.o", c, k]] {
                        let got = printed(&dir, &order);
                        if got != "5 5" {
                            wrong.push(format!("{name} {level} {order:?}: {got}"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The form of a shared static local and of a `weak` variable: data and a
/// guard that says "started", which the function tests. A static local whose
/// value is known at its declaration, or that no other object can define,
/// keeps clang's form.
#[test]
fn a_static_local_and_a_weak_variable_are_guarded() {
    let dir = scratch::scratch("mixed_links_local_form");
    let text = format!(
        "{V}inline int g() {{ static const int m = v + 1; return m + 1; }}\n\
         inline int k() {{ static const int m = 7; return m + 1; }}\n\
         int e() {{ static const int m = v + 1; return m + 1; }}\n\
         static int s() {{ static const int m = v + 1; return m + 1; }}\n\
         namespace N {{ {V}__attribute__((weak)) extern const int w = v + 1;{V4} }}{V4}\
         int u() {{ return g() + k() + s(); }}\n"
    );
    std::fs::write(dir.join("a.cpp"), text).unwrap();
    for level in LEVELS {
        for target in ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-unknown-linux-gnu"] {
            let args = ["-std=c++20", "-w", level, "-S", "-emit-llvm", "-o", "-", "a.cpp", target];
            let (ir, _) = ok(&dir, &args);
            let line = |start: &str| {
                let mut all = ir.lines().filter(|l| l.starts_with(start));
                let l = all.next().unwrap_or_else(|| panic!("{level} {target} {start}: {ir}"));
                assert!(all.next().is_none(), "{level} {target} {start}: twice");
                l
            };
            let of = format!("{level} {target}: {ir}");
            assert!(line("@_ZZ1gvE1m = ").contains("global i32 5, comdat, align 4"), "{of}");
            assert!(line("@_ZGVZ1gvE1m = ").contains("global i64 1, comdat, align 8"), "{of}");
            assert_eq!(ir.matches("@__cxa_guard_acquire(ptr @_ZGVZ1gvE1m)").count(), 1, "{of}");
            assert!(line("@_ZZ1kvE1m = ").contains(" constant i32 7, comdat"), "{of}");
            for data in ["@_ZZ1evE1m = ", "@_ZZL1svE1m = "] {
                assert!(line(data).contains("internal global i32 0, align 4"), "{of}");
            }
            assert!(
                line("@_ZN1N1wE = ").contains("weak dso_local constant i32 5, align 4"),
                "{of}"
            );
            assert!(line("@_ZGVN1N1wE = ").contains("weak dso_local global i64 1, comdat"), "{of}");
            let used = line("@llvm.used = ");
            assert!(used.contains("@_ZGVN1N1wE") && !used.contains("_ZGVZ1g"), "{of}");
            assert_eq!(ir.lines().filter(|l| l.starts_with("@_ZGV")).count(), 4, "{of}");
        }
    }
}

/// The destructor of an object that a thread made runs once, whichever
/// object file the linker keeps.
#[test]
fn a_destructor_runs_once() {
    let header = format!(
        "extern int dead;\nstruct D {{ int n; constexpr D(int x) : n(x) {{}} ~D() {{ ++dead; }} }};\n\
         {V}inline thread_local const D m = D(v + 1); static int q = m.n;{V4}"
    );
    let main = "extern \"C\" int printf(const char *, ...);\n\
        extern \"C\" int pthread_create(unsigned long *, const void *, void *(*)(void *), void *);\n\
        extern \"C\" int pthread_join(unsigned long, void **);\n\
        int one(); int two(); int dead, sum;\n\
        void *run(void *) { sum = one() * 10 + two(); return nullptr; }\n\
        int main() { unsigned long t; pthread_create(&t, nullptr, run, nullptr);\n\
        pthread_join(t, nullptr); printf(\"%d %d\\n\", sum, dead); }\n";
    let dir = scratch::scratch("mixed_links_destructor");
    write_units(&dir, &header, "m.n");
    std::fs::write(dir.join("main.cpp"), main).unwrap();
    run(&dir, "kiln++", &["-c", "main.cpp", "-o", "main.o"]).unwrap();
    for (level, clang) in LEVEL_CLANG {
        for o in ["-O0", "-O2"] {
            let flags = ["-std=c++20", "-w", o, "-c"];
            run(&dir, "kiln++", &[&flags[..], &[level, "one.cpp", "-o", "k.o"]].concat());
            if run(&dir, clang, &[&flags[..], &["two.cpp", "-o", "c.o"]].concat()).is_none() {
                eprintln!("skipping: {clang} not found");
                continue;
            }
            for order in [["main.o", "k.o", "c.o"], ["main.o", "c.o", "k.o"]] {
                let args = [&order[..], &["-pthread"]].concat();
                assert_eq!(printed(&dir, &args), "55 1", "{level} {o} {order:?}");
            }
        }
    }
}

/// The destructor of a static local runs once and on the value, whichever
/// object file the linker takes the variable and the function from.
#[test]
fn a_destructor_of_a_static_local_runs_once() {
    let mut wrong = Vec::new();
    for storage in ["static", "static thread_local"] {
        let dir = scratch::scratch(&format!("mixed_links_local_{}", storage.len()));
        let header = format!(
            "extern \"C\" int printf(const char *, ...);\nstruct D {{ int n; constexpr D(int x) : n(x) \
             {{}} ~D() {{ printf(\"dead %d\\n\", n); }} }};\n\
             {V}inline int g() {{ {storage} const D m = D(v + 1); return m.n + 1; }}{V4}"
        );
        write_units(&dir, &header, "g() - 1");
        std::fs::write(dir.join("main.cpp"), MAIN).unwrap();
        run(&dir, "kiln++", &["-c", "main.cpp", "-o", "main.o"]).unwrap();
        for (level, clang) in LEVEL_CLANG {
            for (k, c) in [("-O0", "-O0"), ("-O0", "-O2"), ("-O2", "-O0"), ("-O2", "-O2")] {
                let flags = ["-std=c++20", "-w", "-c"];
                run(&dir, "kiln++", &[&flags[..], &[k, level, "one.cpp", "-o", "k.o"]].concat());
                if run(&dir, clang, &[&flags[..], &[c, "two.cpp", "-o", "c.o"]].concat()).is_none()
                {
                    eprintln!("skipping: {clang} not found");
                    continue;
                }
                for order in [["main.o", "k.o", "c.o"], ["main.o", "c.o", "k.o"]] {
                    let got = printed(&dir, &order);
                    if got != "5 5\ndead 5" {
                        wrong.push(format!("{storage} {level} {k} {c} {order:?}: {got}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The form of such a `thread_local` variable, for both targets: data, a
/// guard that says "started" in the variable's comdat, and a wrapper that
/// runs a start another object file has. One whose value is known at its
/// declaration keeps clang's form.
#[test]
fn a_thread_local_known_late_is_guarded() {
    let dir = scratch::scratch("mixed_links_form");
    let text = format!(
        "{V}inline thread_local const int m = v + 1;{V4}int u() {{ return m; }}\n\
         const int *p() {{ return &m; }}\n\
         inline thread_local const int k = 7;\nint w() {{ return *&k; }}\n"
    );
    std::fs::write(dir.join("a.cpp"), text).unwrap();
    for level in LEVELS {
        for target in ["--target=x86_64-unknown-linux-gnu", "--target=aarch64-unknown-linux-gnu"] {
            let args = ["-std=c++20", "-w", level, "-S", "-emit-llvm", "-o", "-", "a.cpp", target];
            let (ir, _) = ok(&dir, &args);
            let line = |start: &str| {
                let mut all = ir.lines().filter(|l| l.starts_with(start));
                let l = all.next().unwrap_or_else(|| panic!("{level} {target} {start}: {ir}"));
                assert!(all.next().is_none(), "{level} {target} {start}: twice");
                l
            };
            let of = format!("{level} {target}");
            assert!(line("@m = ").contains("thread_local constant i32 5, comdat, align 4"), "{of}");
            let guard = line("@_ZGV1m = ");
            assert!(
                guard.contains("thread_local global i64 1, comdat($m), align 8"),
                "{of}: {guard}"
            );
            assert!(line("@llvm.used = ").contains("@_ZGV1m"), "{of}");
            assert!(line("declare extern_weak void @_ZTH1m()").len() > 1, "{of}");
            assert_eq!(ir.matches("call ptr @_ZTW1m()").count(), 2, "{of}");
            assert!(!ir.contains("_ZGV1k") && !ir.contains("_ZTH1k"), "{of}");
            assert!(!ir.contains("call ptr @_ZTW1k()"), "{of}");
        }
    }
    // The facts say what the code does: data, and no start.
    for level in LEVELS {
        let o = kiln(
            &dir,
            &["-std=c++20", "-w", level, super::FACTS, "-fdump-ast", "-fsyntax-only", "a.cpp"],
        );
        let ast = String::from_utf8(o.stdout).unwrap();
        let m = ast.lines().find(|l| l.contains(" m 'const int'")).unwrap();
        assert!(m.contains(" static-init=early-static"), "{level}: {m}");
    }
}

/// The variables of the shared library test: a name, the form and the read.
const LIBRARY_KINDS: [(&str, &str, &str); 8] = [
    ("inline", "inline const int m = v + 1; int Q() { return m; }", "m"),
    ("inline_double", "inline const double m = v + 1; int Q() { return (int)m; }", "m"),
    (
        "member",
        "template <class T> struct C { static const int m; };\n\
         template <class T> const int C<T>::m = v + 1; static int q = C<int>::m + 1;",
        "C<int>::m",
    ),
    ("template", "template <class T> const int m = v + 1; static int q = m<int> + 1;", "m<int>"),
    ("thread_local", "inline thread_local const int m = v + 1; int Q() { return m; }", "m"),
    (
        "weak",
        "namespace N { namespace { extern const int v; }\n\
         __attribute__((weak)) extern const int m = v + 1; int Q() { return m; }\n\
         namespace { extern const int v = 4; } }",
        "N::m",
    ),
    (
        "static_local",
        "inline const int *g() { static const int m = v + 1; return m + 1 ? &m : nullptr; }",
        "*g()",
    ),
    (
        "static_local_destructor",
        "struct P { int n; constexpr P(int x) : n(x) {} ~P() {} }; inline const int *g() {\n\
         static const P m = P(v + 1); return m.n + 1 ? &m.n : nullptr; }",
        "*g()",
    ),
];

/// The `const` objects with a destructor of the shared library test. kiln has
/// them as data where they stand in a namespace and starts them at file scope.
/// The library's start sets the guard of the executable's variable, so it
/// stores the value too.
const DESTRUCTOR_KINDS: [(&str, &str, &str); 5] = [
    ("inline", "inline const P m = P(v + 1);", "m.n"),
    ("weak", "__attribute__((weak)) extern const P m = P(v + 1);", "m.n"),
    ("member", "struct C { static inline const P m = P(v + 1); };", "C::m.n"),
    ("array", "inline const P m[1] = {P(v + 1)};", "m[0].n"),
    ("thread_local", "inline thread_local const P m = P(v + 1);", "m.n"),
];

/// The references and members of the shared library test that refer to a
/// temporary, a variable of its own (`_ZGR1m_`). clang has the value as its
/// data and only binds the reference when it starts, so kiln's data has it too.
/// It can be read-only (`double`, `list`), so kiln's start does not store it.
const TEMPORARY_KINDS: [(&str, &str, &str); 11] = [
    ("inline", "inline const int &m = v + 1;", "m"),
    ("member", "struct C { static inline const int &m = v + 1; };", "C::m"),
    ("template", "template <class T> const int &m = v + 1;", "m<int>"),
    (
        "template_member",
        "template <class T> struct C { static const int &m; };\n\
         template <class T> const int &C<T>::m = v + 1;",
        "C<int>::m",
    ),
    ("double", "inline const double &m = v + 1;", "m"),
    (
        "class",
        "struct S { int n; constexpr S(int x) : n(x) {} }; inline const S &m = S(v + 1);",
        "m.n",
    ),
    ("list", "struct S { int n; }; inline const S &m = {v + 1};", "m.n"),
    ("nested", "struct R { const int &r; }; inline const R &m = {v + 1};", "m.r"),
    ("object", "struct R { const int &r; }; inline R m = {v + 1};", "m.r"),
    ("rvalue", "inline int &&m = v + 1;", "m"),
    ("array", "typedef const int A[2]; inline A &m = {v + 1, 2};", "m[0]"),
];

/// The same with a value known at the declaration, which is not constant only
/// because of a division by zero in it, or that stands beside a call. clang folds
/// the temporary where it emits the variable: at file scope that is the
/// declaration itself.
const NOTED: &str = "constexpr int a[2] = {3, 4};\n\
    constexpr const int &at(double x) { return a[x / 0.0 > 0]; }\n";
const NOTED_KINDS: [(&str, &str, &str); 9] = [
    ("inline", "inline const int &m = at(1) + 1;", "m"),
    ("member", "struct C { static inline const int &m = at(1) + 1; };", "C::m"),
    ("template", "template <class T> const int &m = at(1) + 1;", "m<int>"),
    ("double", "inline const double &m = at(1) + 1;", "m"),
    (
        "class",
        "struct S { int n; constexpr S(int x) : n(x) {} }; inline const S &m = S(at(1) + 1);",
        "m.n",
    ),
    ("nested", "struct R { const int &r; }; inline const R &m = {at(1) + 1};", "m.r"),
    ("object", "struct R { const int &r; }; inline R m = {at(1) + 1};", "m.r"),
    (
        "beside_call",
        "inline int h() { return 1; } struct R { const int &r; int n; }; inline R m = {5, h()};",
        "m.r",
    ),
    (
        "nested_beside_call",
        "inline int h() { return 1; } struct R { const int &r; }; struct S { const R &s; int n; };\n\
         inline S m = {{5}, h()};",
        "m.s.r",
    ),
];

/// The tables of the shared library test, all but the first in a namespace and
/// at file scope.
fn library_kinds() -> Vec<[String; 3]> {
    const P: &str = "struct P { int n; constexpr P(int x) : n(x) {} ~P() {} };\n";
    let mut kinds: Vec<_> = LIBRARY_KINDS.map(|(a, b, c)| [a, b, c].map(String::from)).into();
    let destructor = DESTRUCTOR_KINDS.map(|k| ("destructor", P, k));
    let temporary = TEMPORARY_KINDS.map(|k| ("temporary", "", k));
    let noted = NOTED_KINDS.map(|k| ("noted", NOTED, k));
    for (table, class, (name, form, read)) in destructor.into_iter().chain(temporary).chain(noted) {
        let form = format!("{form} int Q() {{ return {read} + 1; }}");
        kinds.push([format!("{table}_file_{name}"), format!("{class}{form}"), read.into()]);
        let form = format!("{class}namespace N {{\n{V}{form}{V4}\n}}");
        kinds.push([format!("{table}_namespace_{name}"), form, format!("N::{read}")]);
    }
    kinds
}

/// An executable by kiln and a shared library by clang, or the reverse. The
/// library's start finds the executable's variable, which is read-only data
/// when kiln wrote it, and its guard, which says "started".
#[test]
fn a_shared_library_shares_the_variable() {
    const OPEN: &str = "extern \"C\" void *dlopen(const char *, int);\n\
        extern \"C\" void *dlsym(void *, const char *);\n\
        extern \"C\" int printf(const char *, ...);\nint one(); const void *at_one();\n\
        int main() { void *l = dlopen(\"libtwo.so\", 2); if (!l) return 1;\n\
        int b = ((int (*)())dlsym(l, \"two\"))();\n\
        const void *p = ((const void *(*)())dlsym(l, \"at_two\"))();\n\
        int a = one(); printf(\"%d %d%s\\n\", a, b, p == at_one() ? \" one\" : \"\"); }\n";
    const LINKED: &str = "extern \"C\" int printf(const char *, ...);\n\
        extern \"C\" int two(); extern \"C\" const void *at_two(); int one(); const void *at_one();\n\
        int main() { int b = two(); int a = one();\n\
        printf(\"%d %d%s\\n\", a, b, at_two() == at_one() ? \" one\" : \"\"); }\n";
    let kinds = library_kinds();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    let mut wrong: Vec<String> = std::thread::scope(|s| {
        let work = || {
            let mut wrong = Vec::new();
            while let Some([name, form, read]) = kinds.get(next.fetch_add(1, Ordering::Relaxed)) {
                let dir = scratch::scratch(&format!("mixed_links_library_{name}"));
                let w = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
                let header = format!("{V}{form}{V4}");
                w(
                    "one.cpp",
                    &format!(
                        "#define Q q1\n{header}int one() {{ return {read}; }}\n\
                         const void *at_one() {{ return &{read}; }}\n"
                    ),
                );
                w(
                    "two.cpp",
                    &format!(
                        "#define Q q2\n{header}#define E extern \"C\" __attribute__((visibility(\"default\")))\n\
                         E int two() {{ return {read}; }}\nE const void *at_two() {{ return &{read}; }}\n"
                    ),
                );
                w("open.cpp", OPEN);
                w("linked.cpp", LINKED);
                for main in ["open", "linked"] {
                    let source = format!("{main}.cpp");
                    run(&dir, "kiln++", &["-c", &source, "-o", &format!("{main}.o")]).unwrap();
                }
                for (level, clang) in LEVEL_CLANG {
                    for o in ["-O0", "-O2"] {
                        for (exe, lib) in [("kiln++", clang), (clang, "kiln++")] {
                            // The options of both objects and of the library's link,
                            // and whether the two share one variable. clang emits
                            // this temporary before `v` has a value; without data
                            // it does not get the hidden visibility.
                            let visible = name == "temporary_file_class";
                            for (options, link, shared) in [
                                (&[][..], &[][..], true),
                                (&["-fvisibility=hidden"], &[], visible),
                                (&[], &["-Wl,-Bsymbolic"], false),
                            ] {
                                let object = |compiler: &str, args: &[&str]| {
                                    let level =
                                        if compiler == "kiln++" { &[level][..] } else { &[] };
                                    let flags = ["-std=c++20", "-w", o, "-c"];
                                    run(
                                        &dir,
                                        compiler,
                                        &[&flags[..], level, options, args].concat(),
                                    )
                                };
                                let (one, two) = (
                                    ["one.cpp", "-o", "one.o"],
                                    ["two.cpp", "-fPIC", "-o", "two.o"],
                                );
                                if object(exe, &one).is_none() || object(lib, &two).is_none() {
                                    eprintln!("skipping: {clang} not found");
                                    continue;
                                }
                                let so = ["-shared", "two.o", "-o", "libtwo.so"];
                                run(&dir, "kiln++", &[&so[..], link].concat()).unwrap();
                                let here = "-Wl,-rpath,$ORIGIN";
                                let linked = if shared { "5 5 one" } else { "5 5" };
                                for (main, args, want) in [
                                    ("linked.o", vec!["-L.", "-ltwo", here], linked),
                                    ("open.o", vec!["-ldl", here], "5 5"),
                                    ("open.o", vec!["-ldl", here, "-rdynamic"], linked),
                                ] {
                                    let got =
                                        printed(&dir, &[&["one.o", main][..], &args].concat());
                                    if got != want {
                                        wrong.push(format!(
                                            "{name} {level} {o} {exe} loads {lib}, {options:?} {link:?}, \
                                             {main} {args:?}: {got}, not {want}"
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            wrong
        };
        let workers: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    wrong.sort();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
