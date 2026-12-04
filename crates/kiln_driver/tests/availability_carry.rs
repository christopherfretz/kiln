//! WP-4306: clang's `availability` attribute survives a module's
//! declaration image (spec/modules.md §11.11 "Attributes", `Op::Avail`)
//! and a precompiled header's snapshot (spec/pch.md): an importer, or a
//! user of the PCH, diagnoses the uses of unavailable, obsoleted, strict
//! and deprecated declarations (messages, versions, a redeclaration's
//! inherited attribute and a namespace's) exactly as after a replay of
//! the declarations, and as clang++-22 does (checked by hand).
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// Runs kiln++ for the android30 target in `dir`: exit code and stderr.
fn kiln(dir: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(kilnpp())
        .args(["-std=c++26", "--target=aarch64-linux-android30"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), stderr)
}

/// The attributed declarations, #included in the purview of `av` and
/// precompiled as a header.
const AH: &str = "namespace an {\n\
                  int gone() __attribute__((availability(android, unavailable, message=\"use \\\"new\\\"\")));\n\
                  int old() __attribute__((availability(android, deprecated=29.1, replacement=\"neu\")));\n\
                  int later() __attribute__((__availability__(android, strict, introduced=31)));\n\
                  int fine() __attribute__((availability(android, introduced=21, obsoleted=40)));\n\
                  int twice() __attribute__((availability(android, introduced=10)));\n\
                  [[clang::availability(android, obsoleted=30)]] int twice();\n\
                  int other() __attribute__((availability(ios, unavailable)));\n\
                  }\n\
                  namespace __attribute__((availability(android, deprecated=28))) dn { int k(); }\n";
const AM: &str = "export module av;\nexport {\n#include \"a.h\"\n}\n";

/// The uses: four errors and two warnings.
const USES: &str = "int use() {\n\
                    \x20 return an::gone() + an::old() + an::later() + an::fine()\n\
                    \x20      + an::twice() + an::other() + dn::k();\n\
                    }\n";

/// What clang++-22 reports for [`USES`] on line 2 (its notes in `a.h`).
const WANT: [&str; 10] = [
    ":2:14: error: 'gone' is unavailable: not available on Android - use \"new\"",
    "a.h:2:5: note: 'gone' has been explicitly marked unavailable here",
    ":2:27: warning: 'old' is deprecated: first deprecated in Android 29.1",
    "a.h:3:5: note: 'old' has been explicitly marked deprecated here",
    ":2:39: error: 'later' is unavailable: introduced in Android 31 android",
    "a.h:4:5: note: 'later' has been explicitly marked unavailable here",
    // The note names the declaration that wrote the inherited attribute.
    ":3:14: error: 'twice' is unavailable: obsoleted in Android 30",
    "a.h:6:5: note: 'twice' has been explicitly marked unavailable here",
    ":3:40: warning: 'dn' is deprecated: first deprecated in Android 28",
    "a.h:10:65: note: 'dn' has been explicitly marked deprecated here",
];

fn check(what: &str, stderr: &str) {
    for want in WANT {
        assert!(stderr.contains(want), "{what}: {want}\n{stderr}");
    }
    assert!(stderr.contains("2 warnings and 3 errors generated."), "{what}:\n{stderr}");
}

#[test]
fn availability_through_the_declaration_image() {
    let d = scratch("availability-image");
    std::fs::write(d.join("a.h"), AH).unwrap();
    std::fs::write(d.join("a.cppm"), AM).unwrap();
    std::fs::write(d.join("u.cpp"), format!("import av;\n{USES}")).unwrap();
    let (code, v) = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "a.cppm", "-o", "a.pcm"]);
    assert_eq!(code, 0, "{v}");
    assert!(v.contains("with a declaration image of "), "{v}");
    let args = ["-fmodule-file=av=a.pcm", "-fsyntax-only", "u.cpp"];
    let (_, v) = kiln(&d, &[&["-v", "-fkiln-bmi-image"][..], &args].concat());
    assert!(
        v.lines().any(|l| l == "note: imported 'av' from its declaration image"),
        "the image is used:\n{v}"
    );
    let (code, image) = kiln(&d, &[&["-fkiln-bmi-image"][..], &args].concat());
    assert_eq!(code, 1, "{image}");
    let (_, replay) = kiln(&d, &[&["-fno-kiln-bmi-image"][..], &args].concat());
    assert_eq!(image, replay, "image and replay diagnose alike");
    // The use lines are one lower after `import av;`.
    let mut shifted = String::new();
    for l in image.lines() {
        if let Some(rest) = l.strip_prefix("u.cpp:") {
            let (line, tail) = rest.split_once(':').unwrap();
            writeln!(shifted, ":{}:{tail}", line.parse::<u32>().unwrap() - 1).unwrap();
        } else {
            writeln!(shifted, "{l}").unwrap();
        }
    }
    check("image", &shifted);
}

#[test]
fn availability_through_a_precompiled_header() {
    let d = scratch("availability-pch");
    std::fs::write(d.join("a.h"), AH).unwrap();
    std::fs::write(d.join("u.cpp"), USES).unwrap();
    let (code, v) = kiln(&d, &["-x", "c++-header", "a.h", "-o", "a.pch"]);
    assert_eq!(code, 0, "{v}");
    let (code, pch) = kiln(&d, &["-include-pch", "a.pch", "-fsyntax-only", "u.cpp"]);
    assert_eq!(code, 1, "{pch}");
    let (_, plain) = kiln(&d, &["-include", "a.h", "-fsyntax-only", "u.cpp"]);
    assert_eq!(pch, plain, "the PCH diagnoses as the header does");
    check("pch", &pch);
}
