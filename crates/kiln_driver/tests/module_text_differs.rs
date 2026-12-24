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
/// parameters, other constraints. (Each program calls what only its own
/// expansion declares, or is run by the conformance corpus.)
#[test]
fn own_entities() {
    for (m, name) in
        [("td_own", "own"), ("td_helper", "helper"), ("td_pick", "constraint"), ("td_name", "name")]
    {
        let programs =
            ["after", "before"].map(|order| format!("text-differs-{name}-{order}-run.cpp"));
        accepted(
            name,
            &[(m, &format!("{}.cppm", m.replace('_', "-")))],
            &[&programs[0], &programs[1]],
        );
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
