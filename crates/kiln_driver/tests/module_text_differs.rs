//! WP-5893: one header text that a module and its importer expand to
//! different tokens of the same number (spec/modules.md §6).
//!
//! The programs of `tests/conformance/module.global.frag/text-differs-*`
//! print what each declaration means; here they are compiled against the
//! module file (a replay of its source) and against its declaration image,
//! at `-fclang-compat=19` and `22`, and the import is checked to be the one
//! meant.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

fn kiln(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .args(["-v", "-std=c++20", "--target=aarch64-unknown-linux-gnu"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code(), stderr)
}

/// Compiles `modules` and then each of `programs` against them, on both
/// routes and at both levels; every one must be accepted. (A module with a
/// global module fragment has no declaration image, and none is used after
/// other declarations: only `text-differs-helper-after-run.cpp` uses one.)
fn accepted(name: &str, modules: &[(&str, &str)], programs: &[&str]) {
    let dir = scratch(&format!("module-text-differs-{name}"));
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/conformance/module.global.frag");
    let mut bad = Vec::new();
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
            let mut args = vec![level.to_owned(), image.to_owned()];
            for (m, file) in modules {
                let file = src.join("Inputs").join(file);
                let pre = ["--precompile", file.to_str().unwrap(), "-o", &format!("{m}.pcm")]
                    .map(str::to_owned);
                let all: Vec<&str> = args.iter().chain(&pre).map(String::as_str).collect();
                let (code, err) = kiln(&dir, &all);
                assert_eq!(code, Some(0), "{level} {image} {m}:\n{err}");
                args.push(format!("-fmodule-file={m}={m}.pcm"));
            }
            for p in programs {
                let file = src.join(p);
                let mut all: Vec<&str> = args.iter().map(String::as_str).collect();
                all.extend(["-fsyntax-only", file.to_str().unwrap()]);
                let (code, err) = kiln(&dir, &all);
                if code != Some(0) {
                    bad.push(format!("{level} {image} {p}: rejected\n{err}"));
                }
                let uses = image == "-fkiln-bmi-image" && *p == "text-differs-helper-after-run.cpp";
                for (m, _) in modules {
                    let from_image =
                        err.contains(&format!("imported '{m}' from its declaration image"));
                    if from_image != uses {
                        bad.push(format!(
                            "{level} {image} {p}: '{m}' from its image: {from_image}"
                        ));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Another entity in each unit: internal linkage, another name, other
/// parameters. (Each program calls what only its own
/// expansion declares, or is run by the conformance corpus.)
#[test]
fn own_entities() {
    for (m, name) in [("td_own", "own"), ("td_helper", "helper"), ("td_name", "name")] {
        let programs =
            ["after", "before"].map(|order| format!("text-differs-{name}-{order}-run.cpp"));
        accepted(
            name,
            &[(m, &format!("{}.cppm", m.replace('_', "-")))],
            &[&programs[0], &programs[1]],
        );
    }
}

/// Other constraints, of as many tokens: two templates, of which the
/// importer's is the more constrained one ([over.match.best]). (Not in the
/// conformance corpus: its written-reference sweep names the keys of a
/// template by its position, which the two share.)
#[test]
fn other_constraints() {
    let dir = scratch("module-text-differs-constraint");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "h.h",
        "#ifndef H\n#define H\n\
         struct Y { static constexpr bool v = true, w = true; };\n\
         template <class T> concept C1 = T::v;\n\
         template <class T> concept C2 = C1<T> && T::w;\n\
         #endif\n\
         template <class T> requires PICK<T> constexpr int pick(T) { return VALUE; }\n",
    );
    write(
        "m.cppm",
        "module;\n#define PICK C1\n#define VALUE 1\n#include \"h.h\"\nexport module m;\n\
         export using ::pick;\nexport using ::Y;\n\
         export constexpr int from_module() { return pick(Y()); }\n",
    );
    let text = "#define PICK C2\n#define VALUE 2\n#include \"h.h\"\n";
    let use_ = "static_assert(pick(Y()) == 2 && from_module() == 1);\n";
    write("after.cpp", &format!("import m;\n{text}{use_}"));
    write("before.cpp", &format!("{text}import m;\n{use_}"));
    for level in ["-fclang-compat=19", "-fclang-compat=22"] {
        let (code, err) = kiln(&dir, &[level, "--precompile", "m.cppm", "-o", "m.pcm"]);
        assert_eq!(code, Some(0), "{level}:\n{err}");
        for file in ["after.cpp", "before.cpp"] {
            let args = [level, "-fmodule-file=m=m.pcm", "-fsyntax-only", file];
            let (code, err) = kiln(&dir, &args);
            assert_eq!(code, Some(0), "{level} {file}:\n{err}");
        }
    }
}

/// The same entity in each unit, with another body: no redefinition of it
/// or of its default arguments.
#[test]
fn shared_entities() {
    for (m, name) in [("td_shared", "shared"), ("td_assert", "ndebug")] {
        let [a, b] = ["a", "b"].map(|u| format!("{m}_{u}"));
        let [file_a, file_b] = [&a, &b].map(|u| format!("{}.cppm", u.replace('_', "-")));
        let [after, before, modules] = ["after", "before", "modules"]
            .map(|order| format!("text-differs-{name}-{order}-run.cpp"));
        accepted(name, &[(&a, &file_a)], &[&after, &before]);
        accepted(&format!("{name}-modules"), &[(&a, &file_a), (&b, &file_b)], &[&modules]);
    }
}

/// A constant of a header unit is still taken for one of the same name that
/// the importer declares before the import, with any other text: accepted.
#[test]
fn a_header_unit_and_an_earlier_constant() {
    let dir = scratch("module-text-differs-header-unit");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write("h.h", "const int v = VALUE;\n");
    let (code, err) =
        kiln(&dir, &["-DVALUE=1", "-xc++-user-header", "--precompile", "h.h", "-o", "h.pcm"]);
    assert_eq!(code, Some(0), "{err}");
    for value in ["2", "(2)"] {
        write(
            "u.cpp",
            &format!("#define VALUE {value}\n#include \"h.h\"\nimport \"h.h\";\nint x = v;\n"),
        );
        let (code, err) = kiln(&dir, &["-fmodule-file=h.pcm", "-fsyntax-only", "u.cpp"]);
        assert_eq!(code, Some(0), "{value}:\n{err}");
    }
}

/// Where one entity has other tokens in the importer, the module's
/// definition is used, and the importer's own text after the import is told
/// so: not what is another entity, nor what comes before the import.
#[test]
fn the_importer_is_told() {
    let dir = scratch("module-text-differs-warning");
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "h.h",
        "inline int defined() { return VALUE; }\n\
         static int own() { return VALUE; }\n",
    );
    write(
        "m.cppm",
        "module;\n#define VALUE 1\n#include \"h.h\"\nexport module m;\n\
         export int from_module() { return defined() + own(); }\n",
    );
    let text = "#define VALUE 2\n#include \"h.h\"\n";
    let use_ = "int use = defined() + own() + from_module();\n";
    write("after.cpp", &format!("import m;\n{text}{use_}"));
    write("before.cpp", &format!("{text}import m;\n{use_}"));
    write("same.cpp", &format!("import m;\n#define VALUE 1\n#include \"h.h\"\n{use_}"));
    let warning = "h.h:1:1: warning: 'defined' has different tokens here than in module m; \
                   the declaration of module m is used [-Wmodule-text-mismatch]";
    let (code, err) = kiln(&dir, &["--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(code, Some(0), "{err}");
    for (file, flags, n) in [
        ("after.cpp", &["-Wmodule-text-mismatch"][..], 1),
        ("after.cpp", &[][..], 0),
        ("before.cpp", &["-Wmodule-text-mismatch"][..], 0),
        ("same.cpp", &["-Wmodule-text-mismatch"][..], 0),
    ] {
        let args = [&["-fmodule-file=m=m.pcm", "-fsyntax-only", file], flags].concat();
        let (code, err) = kiln(&dir, &args);
        assert_eq!(code, Some(0), "{file} {flags:?}:\n{err}");
        assert_eq!(err.matches(warning).count(), n, "{file} {flags:?}:\n{err}");
        assert_eq!(err.matches("warning: ").count(), n, "{file} {flags:?}:\n{err}");
    }
}
