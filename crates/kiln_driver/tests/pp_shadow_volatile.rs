//! `-fkiln-pp-shadow-volatile=` end to end through `kiln++` (spec/pp.md
//! "Shadow preprocessing", spec/driver.md): a volatile file reached
//! through a symbolic link, or through a search directory that is a
//! symbolic link to a volatile directory, is volatile, so a stable read of
//! a name it rebinds diverges ([cpp.include], [cpp.cond]).
#![forbid(unsafe_code)]
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// A fresh scratch directory with `dirs`, `files` and `links`
/// (`(link, target)`).
fn tree(name: &str, dirs: &[&str], files: &[(&str, &str)], links: &[(&str, &str)]) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("kiln-pp-shadow-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for s in dirs {
        std::fs::create_dir_all(d.join(s)).unwrap();
    }
    for (f, t) in files {
        std::fs::write(d.join(f), t).unwrap();
    }
    for (l, t) in links {
        std::os::unix::fs::symlink(t, d.join(l)).unwrap();
    }
    d
}

/// The record dump of `kiln++ -E` in `dir` with `args`.
fn dump(dir: &Path, args: &[&str]) -> String {
    let o = Command::new(kilnpp())
        .args(["-std=c++26", "-E", "-fkiln-dump-pp-record"])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "kiln++ {args:?}:\n{stderr}");
    let _ = std::fs::remove_dir_all(dir);
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// The `read` line of `name`.
fn read_of<'a>(d: &'a str, name: &str) -> &'a str {
    d.lines()
        .find(|l| l.starts_with("read ") && l.contains(&format!(" {name} ")))
        .unwrap_or_else(|| panic!("no read of {name}:\n{d}"))
}

/// A stable file that is a symbolic link to a volatile file is volatile
/// under either spelling: its `#undef` makes the read diverge.
#[test]
fn file_symlink_into_volatile_dir() {
    let d = tree(
        "file",
        &["own", "dep"],
        &[
            ("own/k.h", "#undef FOO\n"),
            (
                "main.cpp",
                "#include \"dep/k.h\"\n#define FOO 1\n#include \"own/k.h\"\n#ifdef FOO\n#endif\n",
            ),
        ],
        &[("dep/k.h", "../own/k.h")],
    );
    let out = dump(&d, &["-fkiln-pp-shadow-volatile=own", "main.cpp"]);
    assert!(read_of(&out, "FOO").contains(" div="), "{out}");
}

/// A search directory that is a symbolic link to the volatile directory.
#[test]
fn search_dir_symlink_to_volatile_dir() {
    let d = tree(
        "dir",
        &["own"],
        &[
            ("own/k.h", "#undef FOO\n"),
            ("main.cpp", "#define FOO 1\n#include <k.h>\n#ifdef FOO\n#endif\n"),
        ],
        &[("ownlink", "own")],
    );
    let out = dump(&d, &["-Iownlink", "-fkiln-pp-shadow-volatile=own", "main.cpp"]);
    assert!(read_of(&out, "FOO").contains(" div="), "{out}");
}

/// The volatile prefix itself spelled through a symbolic link.
#[test]
fn prefix_through_symlink() {
    let d = tree(
        "prefix",
        &["own"],
        &[
            ("own/k.h", "#undef FOO\n"),
            ("main.cpp", "#define FOO 1\n#include \"own/k.h\"\n#ifdef FOO\n#endif\n"),
        ],
        &[("ownlink", "own")],
    );
    let out = dump(&d, &["-fkiln-pp-shadow-volatile=ownlink", "main.cpp"]);
    assert!(read_of(&out, "FOO").contains(" div="), "{out}");
}

/// Control: a file outside every volatile prefix stays stable.
#[test]
fn stable_file_stays_stable() {
    let d = tree(
        "control",
        &["own", "dep"],
        &[
            ("own/k.h", "#define OWN 1\n"),
            ("dep/k.h", "#undef FOO\n"),
            (
                "main.cpp",
                "#define FOO 1\n#include \"own/k.h\"\n#include \"dep/k.h\"\n#ifdef FOO\n#endif\n",
            ),
        ],
        &[],
    );
    let out = dump(&d, &["-fkiln-pp-shadow-volatile=own", "main.cpp"]);
    assert!(!read_of(&out, "FOO").contains(" div="), "{out}");
}
