//! WP-5893: one name declared by a module's purview and by another
//! translation unit ([basic.link]/8, [basic.scope.scope]/6,
//! [basic.lookup.general]/2; spec/modules.md §5).
//!
//! Declarations attached to different modules declare different entities,
//! and the two conflict only if one precedes the other: a module's
//! declaration precedes what follows its import, and only if it is
//! exported. Each program declares one name in the module's purview with
//! the meaning 5 and in the importer with the meaning 3, and both check
//! that they use their own.
//!
//! Each program is compiled against the module file (a replay of the
//! source) and against the declaration image, at `-fclang-compat=19` and
//! `22`, and the import is checked to be the one meant.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::{Command, Stdio};

use scratch::scratch;

/// Kind, declaration (`#` is the meaning), and the meaning of a use.
const KINDS: &[(&str, &str, &str)] = &[
    ("inline-variable", "inline char name[#] = {};", "sizeof(name)"),
    ("variable", "extern char name[#];", "sizeof(name)"),
    ("inline-function", "constexpr int name() { return #; }", "name()"),
    ("function", "char (&name())[#];", "sizeof(name())"),
    ("class", "struct name { char v[#]; };", "sizeof(name)"),
    ("enumeration", "enum name { name_a = # };", "name_a"),
    ("scoped-enumeration", "enum class name { a = # };", "(int)name::a"),
    ("function-template", "template <class T> constexpr int name(T) { return #; }", "name(1)"),
    ("class-template", "template <class T> struct name { char v[#]; };", "sizeof(name<int>)"),
    ("alias", "using name = char[#];", "sizeof(name)"),
    ("alias-template", "template <class T> using name = T[#];", "sizeof(name<char>)"),
    ("concept", "template <class T> concept name = sizeof(T) == #;", "(name<char[5]> ? 5 : 3)"),
    ("static-variable", "static const int name = #;", "name"),
];

/// The declaration of `kind` with meaning `n`, and a check of it.
fn text(kind: &(&str, &str, &str), n: u8) -> (String, String) {
    (
        format!("{}\n", kind.1.replace('#', &n.to_string())),
        format!("static_assert({} == {n});\n", kind.2),
    )
}

fn kiln(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .args(["-v", "-w", "-std=c++20", "--target=aarch64-unknown-linux-gnu"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code(), stderr)
}

/// Compiles the named modules `units`, each against the ones before it,
/// and `main` against all, from the image and by replay at both levels.
/// `want` is part of the one error, `None` for a valid program; an
/// ambiguity names the two modules. A unit
/// `(name, text, false)` has no declaration image, and only the unit that
/// `main` starts with importing is read from one. Returns what is wrong.
fn problems(
    name: &str,
    units: &[(&str, String, bool)],
    main: &str,
    want: Option<&str>,
) -> Vec<String> {
    problems_used(name, units, main, want, true)
}

/// [`problems`]; `images`: also checks which imports used an image.
fn problems_used(
    name: &str,
    units: &[(&str, String, bool)],
    main: &str,
    want: Option<&str>,
    images: bool,
) -> Vec<String> {
    let dir = scratch(&format!("purview-names-{name}"));
    let mut bad = Vec::new();
    std::fs::write(dir.join("u.cpp"), main).unwrap();
    for (m, text, _) in units {
        std::fs::write(dir.join(format!("{m}.cppm")), text).unwrap();
    }
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
            let mut args = vec![level.to_owned(), image.to_owned()];
            for (m, _, _) in units {
                let own = [format!("{m}.cppm"), "-o".to_owned(), format!("{m}.pcm")];
                let all: Vec<&str> =
                    args.iter().map(String::as_str).chain(["--precompile"]).collect();
                let all = [all, own.iter().map(String::as_str).collect()].concat();
                let (code, err) = kiln(&dir, &all);
                if code != Some(0) {
                    bad.push(format!("{name} {level} {image} {m}:\n{err}"));
                }
                args.push(format!("-fmodule-file={m}={m}.pcm"));
            }
            args.extend(["-fsyntax-only".to_owned(), "u.cpp".to_owned()]);
            let (code, err) = kiln(&dir, &args.iter().map(String::as_str).collect::<Vec<_>>());
            let ok = match want {
                None => code == Some(0),
                // Any conflict: "redefinition of" may come before it.
                Some("") => code == Some(1),
                Some(w) => {
                    code == Some(1) && err.contains(w) && err.matches("error: ").count() == 1
                }
            };
            if !ok {
                bad.push(format!("{name} {level} {image}: want {want:?}:\n{err}"));
            }
            for (m, _, has_image) in units {
                let used = err.contains(&format!("imported '{m}' from its declaration image"));
                let first = main.starts_with(&format!("import {m};"));
                if images && used != (first && *has_image && image == "-fkiln-bmi-image") {
                    bad.push(format!("{name} {level} {image} {m}: image used {used}:\n{err}"));
                }
            }
        }
    }
    bad
}

fn check(bad: &[String]) {
    assert!(bad.is_empty(), "{} problems:\n{}", bad.len(), bad.join("\n----\n"));
}

/// The importer's declaration, before or after `import m;`.
fn importer(decl: &str, use_: &str, before: bool) -> String {
    if before {
        format!("{decl}import m;\n{use_}static_assert(five == 5);\n")
    } else {
        format!("import m;\n{decl}{use_}static_assert(five == 5);\n")
    }
}

/// `m` declares `decl` in its purview, `export ` or nothing before it.
fn module(export: &str, decl: &str, use_: &str) -> [(&'static str, String, bool); 1] {
    [("m", format!("export module m;\n{export}{decl}{use_}export constexpr int five = 5;\n"), true)]
}

/// A name with module linkage precedes nothing in the importer: valid in
/// both orders.
#[test]
fn a_name_the_module_does_not_export_is_another_entity() {
    let mut bad = Vec::new();
    for kind in KINDS {
        let ((md, mu), (ud, uu)) = (text(kind, 5), text(kind, 3));
        for (order, before) in [("before", true), ("after", false)] {
            let name = format!("{}-{order}", kind.0);
            bad.extend(problems(&name, &module("", &md, &mu), &importer(&ud, &uu, before), None));
        }
    }
    check(&bad);
}

/// The error for the name of `kind` found twice.
fn ambiguous(kind: &str) -> &'static str {
    match kind {
        "function" | "inline-function" | "function-template" => "call to 'name' is ambiguous",
        "enumeration" => "reference to 'name_a' is ambiguous",
        _ => "reference to 'name' is ambiguous",
    }
}

/// `static const` cannot be exported ([module.interface]/3).
fn exportable() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str)> {
    KINDS.iter().filter(|k| k.0 != "static-variable")
}

/// An exported name does not precede a declaration before the import: no
/// conflict. A use after the import finds both.
#[test]
fn an_exported_name_and_an_earlier_declaration() {
    let mut bad = Vec::new();
    for kind in exportable() {
        let ((md, mu), (ud, uu)) = (text(kind, 5), text(kind, 3));
        let m = module("export ", &md, &mu);
        let unused = format!("{ud}{uu}import m;\nstatic_assert(five == 5);\n");
        bad.extend(problems(&format!("{}-exported-unused", kind.0), &m, &unused, None));
        let used = importer(&ud, &uu, true);
        let want = Some(ambiguous(kind.0));
        bad.extend(problems(&format!("{}-exported-used", kind.0), &m, &used, want));
    }
    check(&bad);
}

/// An exported name precedes a declaration after the import: a conflict
/// ([basic.link]/8, /11).
#[test]
fn an_exported_name_and_a_later_declaration() {
    let mut bad = Vec::new();
    for kind in exportable() {
        let ((md, mu), (ud, _)) = (text(kind, 5), text(kind, 3));
        let m = module("export ", &md, &mu);
        let main = format!("import m;\n{ud}static_assert(five == 5);\n");
        bad.extend(problems(&format!("{}-exported-after", kind.0), &m, &main, Some("")));
    }
    check(&bad);
}

/// Two modules export one name each, or one exports it and the other has
/// it in its global module fragment: both can be imported.
#[test]
fn two_modules_declare_one_name() {
    let mut bad = Vec::new();
    for kind in exportable() {
        let ((ad, au), (bd, bu)) = (text(kind, 5), text(kind, 3));
        let a = ("a", format!("export module a;\nexport {ad}{au}"), true);
        let b = ("b", format!("export module b;\nexport {bd}{bu}"), true);
        let g = ("b", format!("module;\n{bd}export module b;\n{bu}"), false);
        let (_, use_) = text(kind, 5);
        let both = "import a;\nimport b;\n";
        let units = [a.clone(), b];
        bad.extend(problems(&format!("{}-two", kind.0), &units, both, None));
        let want = Some(ambiguous(kind.0));
        let main = format!("{both}{use_}");
        bad.extend(problems(&format!("{}-two-used", kind.0), &units, &main, want));
        // The global module fragment's name is not visible to the importer.
        for (order, imports) in [("ab", both), ("ba", "import b;\nimport a;\n")] {
            let main = format!("{imports}{use_}");
            let units = [a.clone(), g.clone()];
            bad.extend(problems(&format!("{}-gmf-{order}", kind.0), &units, &main, None));
        }
    }
    check(&bad);
}

/// A name of a re-exported module precedes what follows the import, one of
/// a module only imported there does not. The units of one module see each
/// other's names, exported or not ([basic.scope.scope]/6).
#[test]
fn other_units_of_the_module() {
    let mut bad = Vec::new();
    for kind in exportable() {
        let ((md, mu), (ud, uu)) = (text(kind, 5), text(kind, 3));
        let m = ("m", format!("export module m;\nexport {md}{mu}"), true);
        let r = ("r", "export module r;\nexport import m;\n".to_owned(), true);
        let p = ("r", "export module r;\nimport m;\n".to_owned(), true);
        let after = format!("import r;\n{ud}{uu}");
        let before = format!("{ud}{uu}import r;\n");
        let name = |s: &str| format!("{}-{s}", kind.0);
        let units = [m.clone(), r];
        let main = format!("import r;\n{ud}");
        bad.extend(problems_used(&name("reexport-after"), &units, &main, Some(""), false));
        bad.extend(problems_used(&name("reexport-before"), &units, &before, None, false));
        bad.extend(problems_used(&name("import-after"), &[m, p], &after, None, false));
        // An implementation unit: the interface's names are its own.
        let m = [("m", format!("export module m;\n{md}{mu}"), true)];
        let (_, use_) = text(kind, 5);
        bad.extend(problems_used(&name("impl"), &m, &format!("module m;\n{use_}"), None, false));
        let again = format!("module m;\n{ud}");
        bad.extend(problems_used(&name("impl-again"), &m, &again, Some(""), false));
        // Its global module fragment precedes nothing of the interface.
        let gmf = format!("module;\n{ud}{uu}module m;\nstatic_assert(true);\n");
        bad.extend(problems_used(&name("impl-gmf"), &m, &gmf, None, false));
    }
    check(&bad);
}

/// A constant in the purview of an interface has external linkage, inside
/// `extern "C++"` too, and can be exported ([basic.link]/3.2). One of the
/// global module fragment is internal, and no using-declaration exports it.
#[test]
fn an_exported_constant_of_a_linkage_specification() {
    let dir = scratch("module-purview-names-constants");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "m.cppm",
        "module;\nconst int g = 9;\nexport module m;\n\
         export extern \"C++\" { const int a = 1; constexpr auto f = [](auto x) { return x; }; }\n\
         export extern \"C++\" const int b = 2;\nextern \"C++\" { export const int c = 3; }\n\
         export extern \"C++\" { namespace n { const int d = 4; } }\n\
         extern \"C++\" { const int e = 5; }\n",
    );
    write(
        "t.cpp",
        "import m;\nstatic_assert(a == 1 && b == 2 && c == 3 && n::d == 4 && f(6) == 6);\n",
    );
    write("u.cppm", "module;\nconst int g = 9;\nexport module u;\nexport using ::g;\n");
    // Without braces it is as `extern` ([dcl.link]/8).
    write(
        "v.cppm",
        "module;\nextern \"C++\" const int g = 9;\nextern \"C\" const int h = 9;\n\
         export module v;\nexport using ::g;\nexport using ::h;\n",
    );
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let ok = |args: &[&str]| {
            let (code, messages) = kiln(&dir, &[&[level], args].concat());
            assert!(code == Some(0), "{level} {args:?}: {messages}");
        };
        ok(&["--precompile", "m.cppm", "-o", "m.pcm"]);
        ok(&["-fmodule-file=m=m.pcm", "-fsyntax-only", "t.cpp"]);
        ok(&["-fsyntax-only", "v.cppm"]);
        let (code, messages) = kiln(&dir, &[level, "-fsyntax-only", "u.cppm"]);
        assert!(code == Some(1) && messages.contains("internal linkage"), "{level}: {messages}");
    }
}
