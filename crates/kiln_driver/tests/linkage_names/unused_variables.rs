//! WP-5909. An unused discardable variable is retained exactly when its
//! initialization may do something, also where only a default member
//! initializer does it: the object, clang's object and the query agree.
use super::*;

const COMMON: &str = "int e(); extern int x; extern volatile int vx;\n\
     struct R { int v; R(int); }; struct RT { int v; template <class T> RT(T); };\n\
     struct RD { int v; RD(int); ~RD(); }; struct P0 { virtual ~P0(); }; struct P1 : P0 {};\n\
     extern P0 &p0; constexpr int c2(int i) { return i + 1; }\n";

/// Declarations, the type and initializer of the variable, and whether
/// clang 19 and 22 emit it unused.
const ROWS: &[(&str, &str, &str, bool)] = &[
    ("struct G { int f = e(); };", "G", "{}", true),
    ("struct G { int k; int f = e(); };", "G", "{3}", true),
    ("struct G { int k; int f = e(); };", "G", "{.k = 3}", true),
    ("struct G { int k; int f = e(); };", "G", "(3)", true),
    ("struct G { int f = e(); };", "G", " = G{}", true),
    ("struct G { int f = e(); };", "const G &", " = G{}", true),
    ("struct G { int f = e(); };", "int", " = G{}.f", true),
    ("struct N { int f = e(); }; struct G { N n[2][2]; };", "G", "{}", true),
    ("struct B { int f = e(); }; struct C : B {}; struct G : C { int g; };", "G", "{}", true),
    ("union G { int f = e(); char c; };", "G", "{}", true),
    ("struct G { union { int f = e(); char c; }; };", "G", "{}", true),
    ("struct N { int f = e(); }; struct G { N n{}; };", "G", "{}", true),
    ("struct G { R f = 1; };", "G", "{}", true),
    ("struct G { RT f = 1; };", "G", "{}", true),
    ("struct G { RD f = 1; };", "G", "{}", true),
    ("template <class T> struct T1 { T f = e(); };", "T1<int>", "{}", true),
    ("struct G { int f = [] { return e(); }(); };", "G", "{}", true),
    ("struct G { int *f = new int; };", "G", "{}", true),
    ("struct G { int f = vx; };", "G", "{}", true),
    ("", "auto", " = [i = e()] { return i; }", true),
    ("", "P1 &", " = dynamic_cast<P1 &>(p0)", true),
    // Nothing to run, or nothing that has an effect.
    ("struct G { int f = 3; };", "G", "{}", false),
    ("struct G { int f = c2(1); };", "G", "{}", false),
    ("struct G { int f = x; };", "G", "{}", false),
    ("", "auto", " = [i = x] { return i; }", false),
    ("", "int", " = _Generic(1, int: x, default: e())", false),
    ("", "int", " = __builtin_choose_expr(1, x, e())", false),
];

#[test]
fn an_unused_variable_is_retained_for_its_default_member_initializers() {
    let dir = scratch::scratch("abi-unused-variables");
    let path = dir.join("a.cpp");
    let obj = dir.join("a.o");
    for &(decls, ty, init, kept) in ROWS {
        for (shape, qualified, name) in [
            (format!("inline {ty} a{init};"), "a", "a"),
            (format!("struct S {{ static inline {ty} a{init}; }};"), "S::a", "_ZN1S1aE"),
        ] {
            if init.starts_with('(') && qualified != "a" {
                continue; // no parenthesized initializer in a class
            }
            let source = format!("{COMMON}{decls}\n{shape}\n");
            std::fs::write(&path, &source).unwrap();
            for compat in [19, 22] {
                run(Command::new(env!("CARGO_BIN_EXE_kiln"))
                    .args(["-std=c++20", "-w", "-c"])
                    .arg(format!("-fclang-compat={compat}"))
                    .arg(&path)
                    .arg("-o")
                    .arg(&obj));
                assert_eq!(nm(&obj).contains_key(name), kept, "kiln at {compat}:\n{source}");
                let clang = format!("clang++-{compat}");
                if Command::new(&clang).arg("--version").output().is_ok() {
                    run(Command::new(&clang)
                        .args(["-std=c++20", "-w", "-c"])
                        .arg(&path)
                        .arg("-o")
                        .arg(&obj));
                    assert_eq!(nm(&obj).contains_key(name), kept, "{clang}:\n{source}");
                }
                let tu =
                    parse(&path, compat, None, &["-w".to_owned()], |fe| linkage_names(fe, None));
                let retained = row(&tu, qualified).emission == Emission::Always(Always::Retained);
                assert_eq!(retained, kept, "query at {compat}:\n{source}");
            }
        }
    }
}
