//! The closed-world verdict is independent of selection coverage (WP-5265).
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use kiln_ast::written_refs::{
    InstantiationStatus as Status, InstantiationUnknown as Unknown, RefRole,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};

const CXX20: &[&str] = &["-std=c++20"];
const COMPATS: &[&str] = &["-fclang-compat=19", "-fclang-compat=22"];
const NEVER: Status = Status::NeverInstantiated;
const RESOLVED: Status = Status::Instantiated { resolved: true, discarded: false };
const DISCARDED: Status = Status::Instantiated { resolved: false, discarded: true };

const FUNCTION: &str = "struct Big { char b[2048]; bool operator==(const Big&) const; };
template<class T> bool f(T x) {
    if constexpr (sizeof(T) > 1024) return x == x; // site
    return true;
}
";

fn check(path: &Path, compat: &str, more_args: &[&str], keys: bool, markers: &[(&str, Status)]) {
    let mut args = vec!["-fsyntax-only".to_owned(), compat.to_owned()];
    args.extend(more_args.iter().map(|arg| (*arg).to_owned()));
    args.push(path.to_str().unwrap().to_owned());
    let mut options = FrontEndOptions::default();
    options.written_refs = true;
    options.written_ref_keys = keys;
    options.working_directory = path.parent().map(Path::to_path_buf);
    let report = run_front_end("kiln++", &args, options, |fe| {
        let refs = &fe.ast.written_refs;
        let ix = refs.selection_coverage_index(fe.ast, fe.sm);
        for &(marker, expected) in markers {
            let sites: Vec<_> = refs
                .iter()
                .filter(|(_, row)| {
                    if row.role != RefRole::Operator
                        || !matches!(fe.sm.span_text(row.range), Some("==" | "+"))
                    {
                        return false;
                    }
                    let at = fe.sm.expansion_loc(row.range.lo);
                    let Some(pos) = fe.sm.line_col(at) else { return false };
                    fe.sm
                        .text(pos.file)
                        .lines()
                        .nth((pos.line - 1) as usize)
                        .is_some_and(|line| line.trim_end().ends_with(marker))
                })
                .collect();
            let [(id, _)] = sites.as_slice() else { panic!("{compat} {marker}: {sites:?}") };
            let result = refs.instantiation_verdict(fe.ast, &ix, *id);
            assert_eq!(result.status, expected, "{compat} {marker}: {result:?}");
            assert_eq!(
                result.pattern.is_none(),
                expected == Status::Unknown(Unknown::UnsupportedOwner),
                "{compat} {marker}: {result:?}"
            );
        }
        assert!(refs.instantiation_verdict_faults(fe.ast, &ix).is_empty());
    })
    .unwrap();
    let expected_error = markers.iter().any(|&(_, s)| s == Status::Unknown(Unknown::OpenUnit));
    assert_eq!(report.errors != 0, expected_error, "{compat} {:?}", report.first_error);
    assert!(report.value.is_some());
}

#[test]
fn instantiated_discarded_and_unused_are_distinct() {
    let dir = scratch::scratch("wp-5265-discard");
    let file = dir.join("main.cpp");
    let extern_decl = "extern template bool f<int>(int);\n";
    for (tail, expected) in [
        ("", NEVER),
        ("template bool f<int>(int);", DISCARDED),
        ("template bool f<Big>(Big);", RESOLVED),
        (
            "template bool f<int>(int);\ntemplate bool f<Big>(Big);",
            Status::Instantiated { resolved: true, discarded: true },
        ),
        (extern_decl, Status::Unknown(Unknown::ExternDeclaration)),
        ("extern template bool f<int>(int);\ntemplate bool f<int>(int);", DISCARDED),
    ] {
        std::fs::write(&file, format!("{FUNCTION}{tail}")).unwrap();
        for compat in COMPATS {
            check(&file, compat, CXX20, true, &[("// site", expected)]);
        }
    }
}

#[test]
fn end_of_tu_and_nested_instances_preserve_source_owners() {
    let dir = scratch::scratch("wp-5265-owners");
    let file = dir.join("main.cpp");
    std::fs::write(
        &file,
        "struct X { constexpr bool operator==(const X&) const { return true; } };
namespace n {
template<class T> bool unused(T x) { return x == x; } // unused
template<class T> bool late(T);
bool use_late = late(X{});
template<class T> bool late(T x) { return x == x; } // late
template<class T> struct Box { virtual bool same(T); };
template<class T> bool Box<T>::same(T x) { return x == x; } // virtual
Box<X> vtable;
template<class T> struct Partial;
template<class T> struct Partial<T*> { template<class U> bool eq(U); };
template<class T> template<class U> bool Partial<T*>::eq(U x) { return x == x; } // partial
bool member = Partial<int*>{}.eq(X{});
template<class T> constexpr auto nested(T x) {
    return [x](auto y) { return x == y; }; // nested
}
static_assert(nested(X{})(X{}));
template<class T> constexpr auto unused_nested(T x) {
    return [x](auto y) { return x == y; }; // inner_unused
}
auto lambda = [](auto x) { return x == x; }; // generic
bool called = lambda(X{});
auto idle = [](auto x) { return x == x; }; // idle
template<class T> constexpr bool eval(T x) { return x == x; } // constant
static_assert(eval(X{}));
template<class T> concept nested_constraint = [](auto x) {
    return [](auto y) { return sizeof(y); }(x) == sizeof(long); // checked concept
}(T{});
static_assert(nested_constraint<long> && !nested_constraint<char>);
template<class T> concept idle_constraint = [](auto x) {
    return [](auto y) { return sizeof(y); }(x) == sizeof(long); // idle concept
}(T{});
struct NoEq {};
template<class T, class = typename T::missing> auto failed(T x) -> decltype(x == x); // sfinae
int failed(...);
int fallback = failed(NoEq{});
}
",
    )
    .unwrap();
    let expected = [
        ("// unused", NEVER),
        ("// late", RESOLVED),
        ("// virtual", RESOLVED),
        ("// partial", RESOLVED),
        ("// nested", RESOLVED),
        ("// inner_unused", NEVER),
        ("// generic", RESOLVED),
        ("// idle", NEVER),
        ("// constant", RESOLVED),
        ("// checked concept", RESOLVED),
        ("// idle concept", NEVER),
        ("// sfinae", Status::Unknown(Unknown::SubstitutionSeen)),
    ];
    for compat in COMPATS {
        check(&file, compat, CXX20, true, &expected);
    }
}

#[test]
fn variable_alias_and_default_argument_lambdas_have_unsupported_owners() {
    let dir = scratch::scratch("wp-5265-lambda-owners");
    let file = dir.join("main.cpp");
    std::fs::write(
        &file,
        "struct X { static constexpr int v = 1; constexpr bool operator==(const X&) const { return true; } };
template<class T> constexpr auto vq = [](auto x) { return x == T::v; }; // rebuilt variable
constexpr auto& rvq = vq<X>;
template<class T> constexpr auto vl = [](auto x) { return x == x; }; // called variable
bool vl_use = vl<int>(X{});
template<class T> using A = decltype([](auto x) { return x == x; }(T{})); // alias
A<X>* a;
template<class T, class F = decltype([](auto x) { return x == T{}; })> // default type
bool dt(T) { return true; }
bool dt_use = dt(X{});
template<class T, bool = [](auto x) { return x == x; }(T{})> // default value
bool dv(T) { return true; }
bool dv_use = dv(X{});
template<class T> bool g(T) { auto l = [](auto x) { return x == x; }; return true; } // function
bool g_use = g(X{});
",
    )
    .unwrap();
    let unsupported = Status::Unknown(Unknown::UnsupportedOwner);
    for compat in COMPATS {
        check(
            &file,
            compat,
            CXX20,
            true,
            &[
                ("// rebuilt variable", unsupported),
                ("// called variable", unsupported),
                ("// alias", unsupported),
                ("// default type", unsupported),
                ("// default value", unsupported),
                ("// function", Status::Unknown(Unknown::SubstitutionSeen)),
            ],
        );
    }
}

#[test]
fn cxx20_local_trials_preserve_the_seal() {
    let dir = scratch::scratch("wp-5265-trials");
    let file = dir.join("main.cpp");
    for prefix in ["", "#include <vector>\n"] {
        std::fs::write(
            &file,
            format!(
                "{prefix}struct C {{}};
C g() {{ C c; return c; }}
template<class T> int ops(T t) {{ return t + 1; }} // used
int r = ops(2);
template<class T> bool unused(T t) {{ return t == t; }} // unused
"
            ),
        )
        .unwrap();
        for compat in COMPATS {
            check(&file, compat, CXX20, true, &[("// used", RESOLVED), ("// unused", NEVER)]);
        }
    }
}

#[test]
fn reflection_use_rather_than_language_mode_prevents_the_seal() {
    let dir = scratch::scratch("wp-5265-reflection");
    let file = dir.join("main.cpp");
    let patterns = "template<class T> int used(T t) { return t + 1; } // used
int r = used(2);
template<class T> bool unused(T t) { return t == t; } // unused
";
    let incomplete = Status::Unknown(Unknown::IncompleteEvidence);
    for (prefix, used, unused) in [
        ("", RESOLVED, NEVER),
        ("consteval { int local = 0; }\n", RESOLVED, NEVER),
        ("constexpr auto info = ^^int;\n", incomplete, incomplete),
        ("template<auto R> using Spliced = [: R :];\n", incomplete, incomplete),
    ] {
        std::fs::write(&file, format!("{prefix}{patterns}")).unwrap();
        for compat in COMPATS {
            check(
                &file,
                compat,
                &["-std=c++26"],
                true,
                &[("// used", used), ("// unused", unused)],
            );
        }
    }
}

#[test]
fn external_instantiation_declarations_block_their_members() {
    let dir = scratch::scratch("wp-5265-extern");
    let file = dir.join("main.cpp");
    std::fs::write(
        &file,
        "template<class T> struct Ext { bool eq(T x) { return x == x; } }; // class
extern template struct Ext<int>;
template<class T> struct Mem { bool eq(T x) { return x == x; } }; // member
extern template bool Mem<int>::eq(int);
template<class T> bool var = T{} == T{}; // variable
extern template bool var<int>;
template<class T> bool unused(T x) { return x == x; } // unrelated
struct X { bool operator==(const X&) const; };
template<class T> auto ret(T x) -> decltype(x == x); // signature
extern template auto ret(X) -> bool;
template<class T> struct Guide { };
template<class T> Guide(T x) -> Guide<decltype(x == x)>; // guide
",
    )
    .unwrap();
    for compat in COMPATS {
        check(
            &file,
            compat,
            CXX20,
            true,
            &[
                ("// class", Status::Unknown(Unknown::ExternDeclaration)),
                ("// member", Status::Unknown(Unknown::ExternDeclaration)),
                ("// variable", Status::Unknown(Unknown::UnsupportedOwner)),
                ("// unrelated", NEVER),
                ("// signature", Status::Unknown(Unknown::ExternDeclaration)),
                ("// guide", Status::Unknown(Unknown::UnsupportedOwner)),
            ],
        );
    }
}

#[test]
fn errors_leave_the_unit_open_and_macro_sites_have_no_bits() {
    let dir = scratch::scratch("wp-5265-errors-macros");
    let error = dir.join("error.cpp");
    std::fs::write(&error, format!("{FUNCTION}int bad = missing;\n")).unwrap();
    let macros = dir.join("macros.cpp");
    std::fs::write(
        &macros,
        "#define EQ(x) x == x
struct X { bool operator==(const X&) const; };
template<class T> bool f(T x) { return EQ(x); } // macro
template bool f<X>(X);
",
    )
    .unwrap();
    for compat in COMPATS {
        check(&error, compat, CXX20, true, &[("// site", Status::Unknown(Unknown::OpenUnit))]);
        check(
            &macros,
            compat,
            CXX20,
            true,
            &[("// macro", Status::Instantiated { resolved: false, discarded: false })],
        );
    }
}

fn kiln(dir: &Path, compat: &str, args: &[&str]) -> String {
    let output = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .args(["-std=c++20", "-fkiln-written-ref-keys", compat])
        .args(args)
        .output()
        .unwrap();
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{compat} {args:?}\n{diagnostic}");
    diagnostic
}

#[test]
fn a_module_image_and_its_export_keep_the_verdict_open() {
    let dir = scratch::scratch("wp-5265-artifacts");
    std::fs::write(dir.join("pattern.hpp"), FUNCTION).unwrap();
    std::fs::write(dir.join("textual.cpp"), "#include \"pattern.hpp\"\n").unwrap();
    std::fs::write(
        dir.join("pattern.cppm"),
        format!("export module pattern;\nexport {{ {FUNCTION} }}"),
    )
    .unwrap();
    std::fs::write(dir.join("import.cpp"), "import pattern;\n").unwrap();
    let artifact = [("// site", Status::Unknown(Unknown::Artifact))];
    for compat in COMPATS {
        check(&dir.join("textual.cpp"), compat, CXX20, true, &[("// site", NEVER)]);
        check(
            &dir.join("textual.cpp"),
            compat,
            CXX20,
            false,
            &[("// site", Status::Unknown(Unknown::RecordingOff))],
        );
        kiln(
            &dir,
            compat,
            &[
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                "pattern.cppm",
                "-o",
                "pattern.pcm",
            ],
        );
        let module = format!("-fmodule-file=pattern={}", dir.join("pattern.pcm").display());
        let diagnostic =
            kiln(&dir, compat, &["-v", "-fsyntax-only", "-fkiln-bmi-image", &module, "import.cpp"]);
        assert!(
            diagnostic.contains("imported 'pattern' from its declaration image"),
            "{diagnostic}"
        );
        check(
            &dir.join("import.cpp"),
            compat,
            &["-std=c++20", "-fkiln-bmi-image", &module],
            true,
            &artifact,
        );
        check(&dir.join("pattern.cppm"), compat, CXX20, true, &artifact);
    }
}
