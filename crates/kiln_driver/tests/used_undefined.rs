//! The final TU inventory of used-but-undefined entities (WP-4517,
//! [basic.def.odr], [basic.def]).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use kiln_ast::dump::AstNames;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::used_but_undefined;

const FLAG: &str = "-fkiln-dump-used-but-undefined";

fn kiln(dir: &Path, args: &[&str]) -> Output {
    let compiler = PathBuf::from(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = Command::new(compiler).current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "kiln++ {args:?}:\n{}", String::from_utf8_lossy(&out.stderr));
    out
}

fn dump_names(out: &Output) -> Vec<(String, String)> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| {
            let row = line.strip_prefix("used-but-undefined ").unwrap();
            let (kind, rest) = row.split_once(' ').unwrap();
            let (name, _) = rest.split_once(" at ").unwrap();
            (kind.to_owned(), name.trim_matches('"').to_owned())
        })
        .collect()
}

fn keys(names: &[(&str, &str)]) -> Vec<(String, String)> {
    names.iter().map(|&(kind, key)| (kind.to_owned(), key.to_owned())).collect()
}

#[test]
fn inventory_is_ordered_and_shared_with_both_dump_actions() {
    let dir = scratch::scratch("used-undefined");
    std::fs::write(
        dir.join("main.cc"),
        r#"namespace n {
extern int object;
extern int supplied_object;
extern int unused;
int f(int);
int f(long);
int f(int);
int supplied_fn();
struct C {
    static int member;
    static int supplied_member;
    int method() const;
    int field;
    C() = default;
};
C make() { return C(); }
template<class T> int pending(T);
int use(const C& c) {
    return object + supplied_object + f(0) + f(0L) + supplied_fn()
        + C::member + C::supplied_member + c.method() + c.field + pending(0);
}
int supplied_object;
int C::supplied_member;
int supplied_fn() { return 0; }
}
extern "C" int target() { return 1; }
extern "C" int alias() __attribute__((alias("target")));
int use_alias() { return alias(); }
"#,
    )
    .unwrap();
    let expected = keys(&[
        ("Var", "n::object"),
        ("Function", "n::f(int)"),
        ("Function", "n::f(long)"),
        ("Var", "n::C::member"),
        ("CXXMethod", "n::C::method() const"),
        ("Function", "n::pending<int>(int)"),
    ]);
    let main = dir.join("main.cc");
    let args = ["-std=c++20", "-fsyntax-only", main.to_str().unwrap()].map(str::to_owned);
    let report = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        let printer = AstNames::for_keys(fe.ast, fe.sm);
        used_but_undefined(fe.ast)
            .map(|d| {
                assert_eq!(d, fe.ast.first(d));
                (fe.ast.decls.get(d).kind().name().to_owned(), printer.decl_key(d))
            })
            .collect::<Vec<_>>()
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    assert_eq!(report.value, Some(expected.clone()));

    let args = ["-std=c++20", "-fsyntax-only", FLAG, "main.cc"];
    let syntax = kiln(&dir, &args);
    assert_eq!(dump_names(&syntax), expected);
    assert_eq!(kiln(&dir, &args).stdout, syntax.stdout);
    let codegen = kiln(&dir, &["-std=c++20", "-S", "-emit-llvm", FLAG, "main.cc", "-o", "main.ll"]);
    assert_eq!(codegen.stdout, syntax.stdout);
}

#[test]
fn inventory_treats_restored_pch_definitions_as_current_unit() {
    let dir = scratch::scratch("used-undefined-pch");
    std::fs::write(
        dir.join("prefix.h"),
        "int carried_fn() { return 2; }\nint carried_var = 3;\nint missing_fn();\nextern int missing_var;\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.cc"),
        "int use() { return carried_fn() + carried_var + missing_fn() + missing_var; }\n",
    )
    .unwrap();
    kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "prefix.h",
            "-o",
            "prefix.pch",
        ],
    );
    let restored = kiln(
        &dir,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-pch-snapshot=load",
            "-include-pch",
            "prefix.pch",
            "-v",
            FLAG,
            "main.cc",
        ],
    );
    let stderr = String::from_utf8_lossy(&restored.stderr);
    assert!(stderr.contains("snapshot matches; restoring it"), "{stderr}");
    let textual =
        kiln(&dir, &["-std=c++20", "-fsyntax-only", "-include", "prefix.h", FLAG, "main.cc"]);
    let expected = keys(&[("Function", "missing_fn()"), ("Var", "missing_var")]);
    assert_eq!(dump_names(&textual), expected);
    assert_eq!(dump_names(&restored), expected);
}

#[test]
fn dump_distinguishes_variable_template_specializations() {
    let dir = scratch::scratch("used-undefined-variable-template");
    std::fs::write(
        dir.join("main.cc"),
        "namespace n {\n\
         template<class T> extern int external;\n\
         template<class T> int defined = 1;\n\
         int use() { return external<int> + external<long> + defined<int>; }\n}\n",
    )
    .unwrap();
    let out = kiln(&dir, &["-std=c++20", "-fsyntax-only", FLAG, "main.cc"]);
    assert_eq!(
        dump_names(&out),
        keys(&[("Var", "n::external<int>"), ("Var", "n::external<long>")])
    );
}

#[test]
fn inventory_includes_uses_from_reflection_in_an_uninstantiated_template() {
    let dir = scratch::scratch("used-undefined-reflection");
    std::fs::write(
        dir.join("main.cc"),
        r"namespace std::meta {
using info = decltype(^^int);
template<class T> consteval T extract(info);
}
int extract_missing();
int extract_body_callee();
template<int I> int extract_body() { return extract_body_callee() + I; }
template<class T> void unused_extract() {
    constexpr auto direct = std::meta::extract<int (*)()>(^^extract_missing);
    constexpr auto body = std::meta::extract<int (*)()>(^^extract_body<0>);
}
int main() {}
",
    )
    .unwrap();
    let expected =
        keys(&[("Function", "extract_missing()"), ("Function", "extract_body_callee()")]);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let out = kiln(&dir, &["-std=c++26", compat, "-fsyntax-only", FLAG, "main.cc"]);
        assert_eq!(dump_names(&out), expected, "{compat}");
        let ast = kiln(
            &dir,
            &["-std=c++26", compat, "-fdump-ast", "-fdump-ast-filter=extract_body", "main.cc"],
        );
        let dump = String::from_utf8(ast.stdout).unwrap();
        assert!(dump.contains("FunctionDecl used extract_body 'int ()'"), "{compat}: {dump}");
    }
}

#[test]
fn inventory_keys_qualify_special_members_once() {
    let dir = scratch::scratch("used-undefined-special-members");
    std::fs::write(
        dir.join("main.cc"),
        r"namespace r {
struct It { It(); ~It(); };
void f() { It it; }
}
namespace c {
struct Task { struct promise_type { promise_type(); ~promise_type(); }; };
template<class T> struct Box { Box(); ~Box(); };
void f() { Task::promise_type p; Box<int> box; }
}
",
    )
    .unwrap();
    let out = kiln(&dir, &["-std=c++20", "-fsyntax-only", FLAG, "main.cc"]);
    assert_eq!(
        dump_names(&out),
        keys(&[
            ("CXXConstructor", "r::It::It()"),
            ("CXXDestructor", "r::It::~It()"),
            ("CXXConstructor", "c::Task::promise_type::promise_type()"),
            ("CXXDestructor", "c::Task::promise_type::~promise_type()"),
            ("CXXConstructor", "c::Box<int>::Box()"),
            ("CXXDestructor", "c::Box<int>::~Box()"),
        ])
    );
}

#[test]
fn inventory_excludes_compiler_and_recognized_library_builtins() {
    let dir = scratch::scratch("used-undefined-builtins");
    std::fs::write(
        dir.join("main.cc"),
        r#"extern "C" __SIZE_TYPE__ strlen(const char *);
extern "C" int strcmp(const char *, const char *);
namespace client { int strcmp(int, int); }
int user_dependency();
int use(const char *s, const char *t) {
    __builtin_coro_id(32, nullptr, nullptr, nullptr);
    __builtin_coro_begin(nullptr);
    return __builtin_coro_done(__builtin_coro_frame()) +
        static_cast<int>(strlen(s)) + strcmp(s, t) +
        client::strcmp(1, 2) + user_dependency();
}
"#,
    )
    .unwrap();
    let args = ["-std=c++20", "-fsyntax-only", FLAG, "main.cc"];
    let expected =
        keys(&[("Function", "client::strcmp(int, int)"), ("Function", "user_dependency()")]);
    assert_eq!(dump_names(&kiln(&dir, &args)), expected);
    let no_builtin = [&["-fno-builtin"][..], &args].concat();
    let mut expected_without_lib_builtins = keys(&[
        ("Function", "strlen(const char *)"),
        ("Function", "strcmp(const char *, const char *)"),
    ]);
    expected_without_lib_builtins.extend(expected);
    assert_eq!(dump_names(&kiln(&dir, &no_builtin)), expected_without_lib_builtins);
}

#[test]
fn inventory_sees_usable_header_unit_definitions() {
    let dir = scratch::scratch("used-undefined-header-unit");
    std::fs::write(
        dir.join("hu.hpp"),
        r"inline int header_inline() { return 1; }
inline int header_value = 2;
template<class T> T header_instantiation(T x) { return x; }
struct Member { Member() {} ~Member() {} };
struct Implicit { Member member; };
inline int materialize() { Implicit obj; return header_instantiation(3); }
int header_external_fn();
extern int header_external_var;
template<class T> T held(T x) { return x; }
extern template int held(int);
",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.cc"),
        r#"import "hu.hpp";
int use() {
    Implicit obj;
    return header_inline() + header_value + materialize() + header_instantiation(0) +
        header_external_fn() + header_external_var + held(0);
}
"#,
    )
    .unwrap();
    kiln(&dir, &["-std=c++20", "-fmodule-header=user", "hu.hpp", "-o", "hu.pcm"]);
    let out = kiln(&dir, &["-std=c++20", "-fsyntax-only", "-fmodule-file=hu.pcm", FLAG, "main.cc"]);
    assert_eq!(
        dump_names(&out),
        keys(&[
            ("Function", "header_external_fn()"),
            ("Var", "header_external_var"),
            ("Function", "held<int>(int)"),
        ])
    );
}

#[test]
fn inventory_sees_usable_named_module_definitions() {
    let dir = scratch::scratch("used-undefined-module");
    std::fs::write(
        dir.join("m.cppm"),
        r"export module m;
export int imported_noninline() { return 1; }
export inline int imported_inline() { return 2; }
export inline int imported_value = 3;
export int imported_external();
export extern int imported_external_var;
export template<class T> T local_instantiation(T x) { return x; }
export template<class T> int local_variable = 4;
",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.cc"),
        r"import m;
int use() {
    return imported_noninline() + imported_inline() + imported_value +
        imported_external() + imported_external_var + local_instantiation(0) + local_variable<int>;
}
",
    )
    .unwrap();
    kiln(
        &dir,
        &[
            "-std=c++20",
            "-fkiln-bmi-kind=2",
            "-fkiln-bmi-image",
            "--precompile",
            "m.cppm",
            "-o",
            "m.pcm",
        ],
    );
    for image in ["-fno-kiln-bmi-image", "-fkiln-bmi-image"] {
        let out = kiln(
            &dir,
            &["-std=c++20", image, "-v", "-fsyntax-only", "-fmodule-file=m=m.pcm", FLAG, "main.cc"],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            stderr.contains("imported 'm' from its declaration image"),
            image == "-fkiln-bmi-image",
            "{stderr}"
        );
        assert_eq!(
            dump_names(&out),
            keys(&[
                ("Function", "imported_noninline()"),
                ("Function", "imported_external()"),
                ("Var", "imported_external_var"),
            ]),
            "{image}"
        );
    }
}
