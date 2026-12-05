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
fn inventory_leaves_imported_module_definitions_in_their_own_unit() {
    let dir = scratch::scratch("used-undefined-module");
    std::fs::write(
        dir.join("m.cppm"),
        "export module m;\nexport int imported() { return 1; }\n\
         export template<class T> int local_instantiation(T) { return 2; }\n\
         export template<class T> int local_variable = 3;\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("main.cc"),
        "import m;\nint use() { return imported() + local_instantiation(0) + local_variable<int>; }\n",
    )
    .unwrap();
    kiln(&dir, &["-std=c++20", "--precompile", "m.cppm", "-o", "m.pcm"]);
    let out =
        kiln(&dir, &["-std=c++20", "-fsyntax-only", "-fmodule-file=m=m.pcm", FLAG, "main.cc"]);
    assert_eq!(dump_names(&out), keys(&[("Function", "imported()")]));
}
