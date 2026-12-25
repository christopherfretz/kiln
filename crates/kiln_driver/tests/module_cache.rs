//! WP-984: the toolchain's module-file cache for `import std;` and
//! `import std.compat;` (spec/modules.md §11.12, spec/driver.md "Module
//! cache") end to end through `kiln++`: a miss builds and stores, a hit
//! reuses, a changed input rebuilds, compiles racing on a miss all
//! succeed, an unwritable cache falls back to the in-process build, and
//! the cache can be moved and switched off.
//!
//! The tests use a miniature libc++ in a `--sysroot` (`std.cppm` and
//! `std.compat.cppm` over one header) so that a build takes milliseconds,
//! and every cache lives under the target directory (or, where advisory
//! locks do not work there, a temporary directory removed afterwards):
//! nothing here writes to the user's `~/.cache`. WP-1074 added the races
//! with more compiles, a killed one, and a held or stuck entry lock;
//! WP-1050 the pruning of unused entries.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// Whether an advisory lock (`flock`) on a fresh file in `dir` excludes
/// another open of it. It does not on some virtualised file systems (a
/// macOS directory mounted into a Linux container), where racing compiles
/// all build (spec/modules.md §11.12 "Concurrency"). There it sometimes
/// does for one file, so every one of several fresh files must exclude.
fn locks_exclude(dir: &Path) -> bool {
    (0..8).all(|i| {
        let probe = dir.join(format!("kiln-lock-probe-{}-{i}", std::process::id()));
        let open = || {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&probe)
        };
        let excludes = match (open(), open()) {
            (Ok(a), Ok(b)) => {
                a.lock().is_ok() && matches!(b.try_lock(), Err(std::fs::TryLockError::WouldBlock))
            }
            _ => false,
        };
        let _ = std::fs::remove_file(&probe);
        excludes
    })
}

/// Where the tests' directories go: the target directory, unless locks do
/// not exclude there and they do in the system's temporary directory.
fn scratch_base() -> &'static Path {
    static BASE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BASE.get_or_init(|| {
        let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let tmp = std::env::temp_dir();
        if !locks_exclude(&target) && locks_exclude(&tmp) { tmp } else { target }
    })
}

/// A fresh directory under [`scratch_base`].
fn scratch(name: &str) -> scratch::ScratchDir {
    scratch::scratch_in(scratch_base(), name)
}

const STD: &str = "module;\n#include <answer.h>\nexport module std;\n\
                   export namespace std { using ::answer; }\n";
const COMPAT: &str = "module;\n#include <answer.h>\nexport module std.compat;\n\
                      export import std;\nexport using ::answer;\n";
const USE_STD: &str = "import std;\nint main() { return std::answer() == 42 ? 0 : 1; }\n";
const USE_COMPAT: &str =
    "import std.compat;\nint main() { return std::answer() + answer() == 84 ? 0 : 1; }\n";

/// A test directory: a miniature libc++ under `sys/` (headers, module
/// sources and manifest where kiln looks for them), the importers
/// `u.cpp` and `c.cpp`, and the cache root `cache/` (not created).
/// `None` when this toolchain does not take libc++ from the sysroot (an
/// LLVM directory with its own libc++ comes first), so the miniature
/// cannot stand in for it.
fn setup(name: &str) -> Option<scratch::ScratchDir> {
    let d = scratch(name);
    let sys = d.join("sys/usr");
    std::fs::create_dir_all(sys.join("include/c++/v1")).unwrap();
    std::fs::create_dir_all(sys.join("share/libc++/v1")).unwrap();
    std::fs::create_dir_all(sys.join("lib")).unwrap();
    std::fs::write(sys.join("include/c++/v1/answer.h"), "inline int answer() { return 42; }\n")
        .unwrap();
    std::fs::write(sys.join("share/libc++/v1/std.cppm"), STD).unwrap();
    std::fs::write(sys.join("share/libc++/v1/std.compat.cppm"), COMPAT).unwrap();
    std::fs::write(sys.join("lib/libc++.modules.json"), "{}\n").unwrap();
    std::fs::write(d.join("u.cpp"), USE_STD).unwrap();
    std::fs::write(d.join("c.cpp"), USE_COMPAT).unwrap();
    let o = Command::new(kilnpp())
        .args(["--sysroot=sys", "-stdlib=libc++", "-print-file-name=libc++.modules.json"])
        .current_dir(&d)
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&o.stdout).trim().to_owned();
    if Path::new(&printed) != d.join("sys/usr/lib/libc++.modules.json") {
        eprintln!("libc++ does not come from the sysroot here ({printed}); skipping");
        return None;
    }
    Some(d)
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

/// `kiln++ -std=c++20 --sysroot=sys -stdlib=libc++ <args>` in `dir`, with
/// `XDG_CACHE_HOME` and `HOME` under `dir` (so a test that names no cache
/// cannot reach the real one).
fn run(dir: &Path, args: &[&str]) -> Out {
    let o: Output = Command::new(kilnpp())
        .args(["-std=c++20", "--sysroot=sys", "-stdlib=libc++"])
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join("xdg"))
        .env("HOME", dir.join("home"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr,
    }
}

fn ok_out(dir: &Path, args: &[&str]) -> Out {
    let o = run(dir, args);
    assert_eq!(o.code, 0, "kiln++ {args:?}:\n{}", o.stderr);
    o
}

fn ok(dir: &Path, args: &[&str]) -> String {
    ok_out(dir, args).stderr
}

/// The `module cache:` lines of `-v` output.
fn remarks(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .filter_map(|l| l.strip_prefix("kiln++: module cache: "))
        .map(str::to_owned)
        .collect()
}

/// The entry directories under `root` (not its `modules.timestamp`).
fn entries(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    let mut v: Vec<PathBuf> = rd.map(|e| e.unwrap().path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

/// The file names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn miss_builds_then_hit_reuses() {
    let Some(d) = setup("hit") else { return };
    let r = remarks(&ok(&d, &["-v", "-fmodules-cache-path=cache", "-c", "u.cpp", "-o", "u.o"]));
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(r[0].starts_with("building 'std' into '"), "{r:?}");
    let e = entries(&d.join("cache"));
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(names(&e[0]), ["std.pcm", "std.stamp"]);
    assert!(std::fs::read(e[0].join("std.pcm")).unwrap().starts_with(b"KILNBMI\0"));
    let r = remarks(&ok(&d, &["-v", "-fmodules-cache-path=cache", "-c", "u.cpp", "-o", "u.o"]));
    assert_eq!(r, [format!("using '{}' for 'std'", e[0].join("std.pcm").display())]);
    // Without `-v` the cache says nothing.
    assert_eq!(ok(&d, &["-fmodules-cache-path=cache", "-fsyntax-only", "u.cpp"]), "");
    // The object is written (the miniature sysroot has nothing to link).
    std::fs::remove_file(d.join("u.o")).unwrap();
    ok(&d, &["-fmodules-cache-path=cache", "-c", "u.cpp", "-o", "u.o"]);
    assert!(d.join("u.o").is_file());
}

#[cfg(target_os = "linux")]
#[test]
fn cache_miss_builds_under_address_space_cap() {
    let Some(d) = setup("capped") else { return };
    let result = Command::new("sh")
        .args(["-c", r#"ulimit -v 786432 || exit 125; exec "$@""#, "kiln-cap"])
        .arg(kilnpp())
        .args([
            "-std=c++20",
            "--sysroot=sys",
            "-stdlib=libc++",
            "-v",
            "-fmodules-cache-path=cache",
            "-fsyntax-only",
            "u.cpp",
        ])
        .current_dir(&d)
        .env("XDG_CACHE_HOME", d.join("xdg"))
        .env("HOME", d.join("home"))
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    assert_eq!(entries(&d.join("cache")).len(), 1, "{stderr}");
}

/// `-fconstexpr-stats` / `-fconstexpr-profile` / `-fconstexpr-report`
/// describe the importer only: the in-process build of a cache miss prints
/// and writes none of them, though it evaluates (spec/driver.md "Constexpr
/// profile"; [module.import]).
#[test]
fn constexpr_profile_is_the_importers_only() {
    let Some(d) = setup("profile") else { return };
    std::fs::write(
        d.join("sys/usr/include/c++/v1/answer.h"),
        "inline int answer() { return 42; }\nstatic_assert(sizeof(int) >= 2);\n",
    )
    .unwrap();
    std::fs::write(d.join("u.cpp"), format!("{USE_STD}static_assert(1 + 1 == 2);\n")).unwrap();
    let args = ["-fmodules-cache-path=cache", "-fsyntax-only", "-fconstexpr-stats"];
    let mut miss = args.to_vec();
    miss.extend(["-fconstexpr-profile", "-fconstexpr-report=r.ndjson", "u.cpp"]);
    let e = ok(&d, &miss);
    assert_eq!(e.matches("constexpr: steps count=").count(), 1, "{e}");
    assert_eq!(e.matches("===-- kiln constexpr profile:").count(), 1, "{e}");
    assert!(e.contains("===-- kiln constexpr profile: u.cpp --==="), "{e}");
    let report = std::fs::read_to_string(d.join("r.ndjson")).unwrap();
    let locs: Vec<&str> = report.lines().filter_map(|l| l.split('"').nth(3)).collect();
    assert_eq!(locs.iter().filter(|l| l.starts_with("u.cpp:")).count(), 1, "{report}");
    assert!(!report.contains("answer.h"), "{report}");
    assert_eq!(entries(&d.join("cache")).len(), 1, "the miss built std");
}

#[test]
fn std_compat_caches_both_modules() {
    let Some(d) = setup("compat") else { return };
    let r = remarks(&ok(&d, &["-v", "-fmodules-cache-path=cache", "-fsyntax-only", "c.cpp"]));
    assert!(r[0].starts_with("building 'std.compat' into"), "{r:?}");
    let e = entries(&d.join("cache"));
    assert_eq!(e.len(), 1, "{e:?}");
    // Building std.compat built std through the cache as well.
    assert_eq!(names(&e[0]), ["std.compat.pcm", "std.compat.stamp", "std.pcm", "std.stamp"]);
    let r = remarks(&ok(&d, &["-v", "-fmodules-cache-path=cache", "-fsyntax-only", "c.cpp"]));
    assert!(r.iter().all(|l| l.starts_with("using")), "{r:?}");
    assert!(r.iter().any(|l| l.ends_with("for 'std.compat'")), "{r:?}");
    // `import std;` then hits the entry std.compat filled.
    let r = remarks(&ok(&d, &["-v", "-fmodules-cache-path=cache", "-fsyntax-only", "u.cpp"]));
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(r[0].starts_with("using"), "{r:?}");
}

/// The rule in the dependency file `f` in `dir`, unwrapped, as its
/// target and its prerequisites.
fn rule(dir: &Path, f: &str) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join(f)).unwrap().replace(" \\\n  ", " ");
    let first = text.lines().next().unwrap_or_default().to_owned();
    first.split(' ').map(str::to_owned).collect()
}

/// WP-1051 (spec/driver.md "Dependency output", spec/modules.md §11.12):
/// a TU that imports `std` from the cache lists the module file it read
/// (absolute, the path `-v` reports) and not the headers inside it under
/// `-MMD`; under `-MD` the entry's stamped inputs follow as system files.
/// The file is the same on a miss and on a hit, and with either kind of
/// module file; `-fno-module-file-deps` drops the cache entirely.
#[test]
fn depfile_same_on_miss_and_hit() {
    let Some(d) = setup("deps") else { return };
    let dep = ["-fmodules-cache-path=cache", "-c", "u.cpp", "-o", "u.o"];
    let with = |extra: &[&str]| ok(&d, &[extra, &dep[..]].concat());
    // -MMD: the source and the cache entry, on a miss and on a hit.
    let miss = remarks(&with(&["-v", "-MMD", "-MF", "miss.d"]));
    assert!(miss[0].starts_with("building 'std' into '"), "{miss:?}");
    let hit = remarks(&with(&["-v", "-MMD", "-MF", "hit.d"]));
    let pcm = entries(&d.join("cache"))[0].join("std.pcm");
    assert_eq!(hit, [format!("using '{}' for 'std'", pcm.display())]);
    assert!(pcm.is_absolute(), "{}", pcm.display());
    let want = ["u.o:".to_owned(), "u.cpp".to_owned(), pcm.display().to_string()];
    assert_eq!(rule(&d, "miss.d"), want);
    assert_eq!(std::fs::read(d.join("miss.d")).unwrap(), std::fs::read(d.join("hit.d")).unwrap());
    // The other kind of module file reads the same entry.
    with(&["-fkiln-bmi-image", "-MMD", "-MF", "img.d"]);
    assert_eq!(std::fs::read(d.join("img.d")).unwrap(), std::fs::read(d.join("hit.d")).unwrap());
    // -MP: a phony rule for the entry too.
    with(&["-MMD", "-MP", "-MF", "mp.d"]);
    let mp = std::fs::read_to_string(d.join("mp.d")).unwrap();
    assert!(mp.ends_with(&format!("\n{}:\n", pcm.display())), "{mp}");
    // -fno-module-file-deps: neither the entry nor its inputs.
    with(&["-fno-module-file-deps", "-MD", "-MF", "no.d"]);
    assert_eq!(rule(&d, "no.d"), ["u.o:", "u.cpp"]);
    // -MD on a miss (a fresh cache) and on a hit: the entry, then the
    // stamped inputs (std.cppm first, then the header it includes).
    let md = ["-fmodules-cache-path=cache2", "-c", "u.cpp", "-o", "u.o", "-MD"];
    let miss = remarks(&ok(&d, &[&["-v", "-MF", "mdmiss.d"][..], &md].concat()));
    assert!(miss[0].starts_with("building 'std' into '"), "{miss:?}");
    let hit = remarks(&ok(&d, &[&["-v", "-MF", "mdhit.d"][..], &md].concat()));
    assert!(hit[0].starts_with("using"), "{hit:?}");
    assert_eq!(
        std::fs::read(d.join("mdmiss.d")).unwrap(),
        std::fs::read(d.join("mdhit.d")).unwrap()
    );
    let r = rule(&d, "mdmiss.d");
    let pcm2 = entries(&d.join("cache2"))[0].join("std.pcm");
    assert_eq!(r[..3], ["u.o:".to_owned(), "u.cpp".to_owned(), pcm2.display().to_string()]);
    assert_eq!(r.len(), 5, "{r:?}");
    assert!(r[3].ends_with("share/libc++/v1/std.cppm"), "{r:?}");
    assert!(r[4].ends_with("include/c++/v1/answer.h"), "{r:?}");
    // `import std.compat;` lists both entries it read.
    ok(&d, &["-fmodules-cache-path=cache", "-fsyntax-only", "-MMD", "-MF", "c.d", "c.cpp"]);
    let e = entries(&d.join("cache"))[0].clone();
    let c = rule(&d, "c.d");
    assert_eq!(c[..2], ["c.o:", "c.cpp"]);
    let mut listed = c[2..].to_vec();
    listed.sort();
    assert_eq!(
        listed,
        [e.join("std.compat.pcm").display().to_string(), e.join("std.pcm").display().to_string()]
    );
}

/// The lines of `-v` for `import std;` with an entry that cannot be read
/// because of `why`, which is built again.
fn repaired(pcm: &Path, why: &str) -> [String; 2] {
    let pcm = pcm.display();
    [
        format!("module file '{pcm}' {why}; building 'std' from its source"),
        format!("building 'std' into '{pcm}'"),
    ]
}

/// WP-5749: the stamp vouches for a module file's size and recorded
/// checksum, not for its every byte. An entry whose stamp is good and whose
/// module file cannot be read (damaged, or of another build that renamed
/// its own into place) is no error: the compile says why under `-v`, never
/// that it uses the entry, and builds the entry again, which the next one
/// uses. Without `-v` nothing is said. The same file named on the command
/// line is an error.
#[test]
fn an_entry_that_cannot_be_read_is_built_again() {
    use kiln_pp::bmi;
    let Some(d) = setup("unreadable") else { return };
    let args = ["-v", "-fmodules-cache-path=cache", "-MD", "-MF", "u.d", "-c", "u.cpp"];
    ok(&d, &args);
    let e = entries(&d.join("cache")).remove(0);
    let (pcm, stamp) = (e.join("std.pcm"), e.join("std.stamp"));
    let using = [format!("using '{}' for 'std'", pcm.display())];
    assert_eq!(remarks(&ok(&d, &args)), using);
    let good = std::fs::read(&pcm).unwrap();
    let text = std::fs::read_to_string(&stamp).unwrap();
    let deps = std::fs::read_to_string(d.join("u.d")).unwrap();
    let mut other = bmi::read(&good).unwrap();
    other.build = "0".repeat(32);
    let mine = kiln_driver::version::build_id().unwrap();
    let foreign = format!(
        "was written by another build of kiln ({}); this is build {mine}: build the module file \
         again",
        other.build
    );
    // The checksum is the last 8 bytes, over all before them.
    let edited = |at: usize, byte: u8| {
        let mut b = good.clone();
        b[at] = byte;
        b
    };
    let middle = good.len() / 2;
    let flipped = edited(middle, good[middle] ^ 1);
    for (bytes, why) in [
        (flipped, "is corrupt: checksum mismatch"),
        (bmi::write(&other), &foreign),
        (edited(8, 3), "has format version 3, expected 4"),
        (edited(8, 5), "has format version 5, expected 4"),
    ] {
        let vouched = {
            let line = text.lines().nth(2).unwrap();
            let (sum, path) = (bytes.last_chunk::<8>().unwrap(), pcm.display());
            text.replace(line, &format!("{} {:016x} {path}", bytes.len(), u64::from_le_bytes(*sum)))
        };
        for verbose in [true, false] {
            std::fs::write(&pcm, &bytes).unwrap();
            std::fs::write(&stamp, &vouched).unwrap();
            let named = format!("-fmodule-file=std={}", pcm.display());
            let o = run(&d, &[&named, "-fsyntax-only", "u.cpp"]);
            assert_eq!(o.code, 1, "{why}: {}", o.stderr);
            assert!(o.stderr.contains("fatal error: ") && o.stderr.contains(why), "{}", o.stderr);
            let out = ok(&d, if verbose { &args } else { &args[1..] });
            assert!(!out.contains("error: ") && !out.contains("warning: "), "{why}: {out}");
            if verbose {
                assert_eq!(remarks(&out), repaired(&pcm, why));
            } else {
                assert_eq!(out, "", "{why}");
            }
            assert_eq!(std::fs::read_to_string(d.join("u.d")).unwrap(), deps, "{why}");
            // The compile itself repaired the entry, and the next uses it.
            assert_eq!(std::fs::read(&pcm).unwrap(), good, "{why}");
            assert_eq!(std::fs::read_to_string(&stamp).unwrap(), text, "{why}");
            assert_eq!(names(&e), ["std.pcm", "std.stamp"], "{why}");
            assert_eq!(remarks(&ok(&d, &args)), using, "{why}");
        }
    }
    // One of another size fails its stamp: a miss, without a reason.
    std::fs::write(&pcm, &good[..middle]).unwrap();
    assert_eq!(remarks(&ok(&d, &args)), repaired(&pcm, "")[1..]);
    assert_eq!(remarks(&ok(&d, &args)), using);
}

/// WP-5749: an entry that cannot be read and cannot be built again either
/// (here its lock cannot be taken, as in a directory that cannot be
/// written) is left alone, and `std` is built from its source: no error,
/// and `-v` says why.
#[test]
fn an_entry_that_cannot_be_repaired_is_no_error() {
    let Some(d) = setup("unrepairable") else { return };
    let args = ["-v", "-fmodules-cache-path=cache", "-MD", "-MF", "u.d", "-c", "u.cpp"];
    ok(&d, &args);
    let e = entries(&d.join("cache")).remove(0);
    let pcm = e.join("std.pcm");
    let mut bytes = std::fs::read(&pcm).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    std::fs::write(&pcm, &bytes).unwrap();
    std::fs::create_dir(e.join("std.lock")).unwrap();
    for _ in 0..2 {
        let out = ok(&d, &args);
        assert!(!out.contains("error: ") && !out.contains("warning: "), "{out}");
        let r = remarks(&out);
        assert_eq!(r.len(), 2, "{r:?}");
        assert_eq!(r[0], repaired(&pcm, "is corrupt: checksum mismatch")[0]);
        assert!(r[1].starts_with(&format!("cannot lock '{}': ", e.join("std.lock").display())));
        assert_eq!(std::fs::read(&pcm).unwrap(), bytes);
        let deps = std::fs::read_to_string(d.join("u.d")).unwrap();
        assert!(deps.contains("std.cppm") && !deps.contains("std.pcm"), "{deps}");
    }
    assert_eq!(ok(&d, &args[1..]), "");
    std::fs::remove_dir(e.join("std.lock")).unwrap();
    assert_eq!(remarks(&ok(&d, &args)), repaired(&pcm, "is corrupt: checksum mismatch"));
}

/// WP-5749: compiles that find the same damaged entry at once all succeed;
/// one builds it again and the others wait for that and use it.
#[test]
fn racing_repairs_build_once() {
    let Some(d) = setup("repairs") else { return };
    for round in 0..4 {
        race(&d, 1);
        let e = entries(&d.join("cache")).remove(0);
        for name in ["std.pcm", "std.compat.pcm"] {
            let mut bytes = std::fs::read(e.join(name)).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 1;
            std::fs::write(e.join(name), bytes).unwrap();
        }
        let errs = race(&d, 8);
        let count = |what: &str| -> usize {
            errs.iter().map(|e| remarks(e).iter().filter(|l| l.starts_with(what)).count()).sum()
        };
        let built = count("building 'std.compat' into");
        if locks_exclude(scratch_base()) {
            assert_eq!(built, 1, "{round}: {errs:#?}");
            assert_eq!(count("using '") + count("building 'std"), 16, "{errs:#?}");
        } else {
            assert!(built >= 1, "{round}: {errs:#?}");
        }
        check_settled(&d, "cache");
    }
}

#[test]
fn changed_inputs_rebuild() {
    let Some(d) = setup("stale") else { return };
    let args = ["-v", "-fmodules-cache-path=cache", "-fsyntax-only", "u.cpp"];
    ok(&d, &args);
    // A header the module includes, edited in place: same key, stale stamp.
    let h = d.join("sys/usr/include/c++/v1/answer.h");
    std::fs::write(&h, "inline int answer() { return 40 + 2; }\n").unwrap();
    let r = remarks(&ok(&d, &args));
    assert!(r[0].starts_with("building 'std'"), "{r:?}");
    assert_eq!(entries(&d.join("cache")).len(), 1);
    // A damaged module file fails its stamp and is rebuilt.
    let e = entries(&d.join("cache"));
    std::fs::write(e[0].join("std.pcm"), b"KILNBMI\0").unwrap();
    let r = remarks(&ok(&d, &args));
    assert!(r[0].starts_with("building 'std'"), "{r:?}");
    assert!(remarks(&ok(&d, &args))[0].starts_with("using"));
    // Another build of kiln wrote the entry (WP-5749): a miss without a
    // message, and its files are replaced, not kept beside the new ones.
    let stamp = e[0].join("std.stamp");
    let text = std::fs::read_to_string(&stamp).unwrap();
    let mine = format!("build {}", kiln_driver::version::build_id().unwrap());
    assert_eq!(text.lines().nth(1), Some(mine.as_str()));
    std::fs::write(&stamp, text.replace(&mine, "build 0123456789ab")).unwrap();
    let out = ok(&d, &args);
    let r = remarks(&out);
    assert!(r[0].starts_with("building 'std'"), "{r:?}");
    assert!(!out.contains("another build") && !out.contains("error: "), "{out}");
    assert_eq!(entries(&d.join("cache")), e);
    assert_eq!(names(&e[0]), ["std.pcm", "std.stamp"]);
    assert_eq!(std::fs::read_to_string(&stamp).unwrap(), text);
    assert!(remarks(&ok(&d, &args))[0].starts_with("using"));
    // A different std.cppm, or a different configuration, is another key.
    std::fs::write(d.join("sys/usr/share/libc++/v1/std.cppm"), format!("{STD}// v2\n")).unwrap();
    ok(&d, &args);
    assert_eq!(entries(&d.join("cache")).len(), 2);
    ok(&d, &["-DX=1", "-fmodules-cache-path=cache", "-fsyntax-only", "u.cpp"]);
    ok(&d, &["-fno-exceptions", "-fmodules-cache-path=cache", "-fsyntax-only", "u.cpp"]);
    assert_eq!(entries(&d.join("cache")).len(), 4);
}

/// Starts `kiln++ -std=c++20 --sysroot=sys -stdlib=libc++
/// -fmodules-cache-path=cache <args>` in `dir`, with standard error piped.
fn spawn(dir: &Path, args: &[&str]) -> Child {
    Command::new(kilnpp())
        .args(["-std=c++20", "--sysroot=sys", "-stdlib=libc++", "-fmodules-cache-path=cache"])
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join("xdg"))
        .env("HOME", dir.join("home"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// `n` compiles of `c.cpp` started together on a cold cache, each with
/// `-v`; their standard errors, after checking that every one succeeded.
fn race(d: &Path, n: usize) -> Vec<String> {
    let children: Vec<_> =
        (0..n).map(|i| spawn(d, &["-v", "-c", "c.cpp", "-o", &format!("c{i}.o")])).collect();
    children
        .into_iter()
        .map(|c| {
            let o = c.wait_with_output().unwrap();
            let err = String::from_utf8_lossy(&o.stderr).into_owned();
            assert!(o.status.success(), "{err}");
            err
        })
        .collect()
}

/// After a race: one entry in `<d>/<cache>`, holding the two module files
/// and their stamps and nothing else (no temporary or lock file), which
/// the next compile uses.
fn check_settled(d: &Path, cache: &str) {
    let e = entries(&d.join(cache));
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(names(&e[0]), ["std.compat.pcm", "std.compat.stamp", "std.pcm", "std.stamp"]);
    let path = format!("-fmodules-cache-path={cache}");
    let r = remarks(&ok(d, &["-v", &path, "-fsyntax-only", "c.cpp"]));
    assert!(r.iter().all(|l| l.starts_with("using")), "{r:?}");
}

#[test]
fn racing_misses_all_succeed() {
    let Some(d) = setup("race") else { return };
    race(&d, 4);
    check_settled(&d, "cache");
}

/// WP-1074: before the entry lock, every racer built and renamed both
/// files, and the module file and the stamp left last could come from
/// different racers (about 1 in 12 races of 16), so the next compile
/// missed. Now exactly one racer builds; the others wait and use it.
#[test]
fn many_racing_misses_build_once() {
    let Some(d) = setup("race16") else { return };
    let errs = race(&d, 16);
    let built: usize = errs
        .iter()
        .map(|e| remarks(e).iter().filter(|l| l.starts_with("building 'std.compat' into")).count())
        .sum();
    // Where locks do not exclude, every racer may build.
    if locks_exclude(scratch_base()) {
        assert_eq!(built, 1, "{errs:#?}");
    } else {
        assert!(built >= 1, "{errs:#?}");
    }
    check_settled(&d, "cache");
}

/// WP-1074: a racer killed (SIGKILL) at some point of its compile, maybe
/// while it holds the lock and builds, neither fails the others nor
/// leaves a file behind.
#[test]
fn killed_racer_leaves_no_trace() {
    let Some(d) = setup("killed") else { return };
    for (round, delay) in [0u64, 15, 40].into_iter().enumerate() {
        let cache = format!("-fmodules-cache-path=cache{round}");
        let mut victim = spawn(&d, &[&cache, "-c", "c.cpp", "-o", "k.o"]);
        let others: Vec<_> =
            (0..5).map(|i| spawn(&d, &[&cache, "-c", "c.cpp", "-o", &format!("c{i}.o")])).collect();
        std::thread::sleep(std::time::Duration::from_millis(delay));
        let _ = victim.kill();
        let _ = victim.wait();
        for c in others {
            let o = c.wait_with_output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        }
        // The next compile finishes whatever the victim left, if anything.
        ok(&d, &[&cache, "-fsyntax-only", "c.cpp"]);
        check_settled(&d, &format!("cache{round}"));
    }
}

/// The entry directory `d`'s cache settles on for `c.cpp`, made a miss
/// again: both stamps removed.
fn emptied_entry(d: &Path) -> PathBuf {
    ok(d, &["-fmodules-cache-path=cache", "-fsyntax-only", "c.cpp"]);
    let e = entries(&d.join("cache")).remove(0);
    std::fs::remove_file(e.join("std.stamp")).unwrap();
    std::fs::remove_file(e.join("std.compat.stamp")).unwrap();
    e
}

/// Holds `<entry>/std.compat.lock` as a compile building `std.compat`
/// would.
fn hold_lock(entry: &Path) -> std::fs::File {
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(entry.join("std.compat.lock"))
        .unwrap();
    f.lock().unwrap();
    f
}

/// WP-1074: a miss waits while another compile holds the entry's lock;
/// when the holder goes away (here it closes the lock file; a killed one
/// is released by the kernel the same way) it builds, clearing the
/// temporary files the holder left, and removes the lock file.
#[test]
fn miss_waits_for_the_lock_holder() {
    let Some(d) = setup("held") else { return };
    if !locks_exclude(scratch_base()) {
        eprintln!("advisory locks do not exclude here; skipping");
        return;
    }
    let e = emptied_entry(&d);
    let left = ["std.compat.pcm.tmp.4242", "std.pcm.tmp.4242", "std.stamp.tmp.4242.ThreadId(1).7"];
    for f in left {
        std::fs::write(e.join(f), "partial").unwrap();
    }
    let held = hold_lock(&e);
    let mut child = spawn(&d, &["-v", "-fsyntax-only", "c.cpp"]);
    let mut err = std::io::BufReader::new(child.stderr.take().unwrap());
    let mut text = String::new();
    // Read up to the wait remark: the child now waits on the lock.
    loop {
        let mut line = String::new();
        assert!(std::io::BufRead::read_line(&mut err, &mut line).unwrap() > 0, "{text}");
        text.push_str(&line);
        if line.contains("waiting for another compile building 'std.compat'") {
            break;
        }
    }
    assert!(child.try_wait().unwrap().is_none(), "{text}");
    drop(held);
    std::io::Read::read_to_string(&mut err, &mut text).unwrap();
    assert!(child.wait().unwrap().success(), "{text}");
    let r = remarks(&text);
    assert!(r[1].starts_with("building 'std.compat' into"), "{r:?}");
    check_settled(&d, "cache");
}

/// WP-1074: a holder that never finishes delays a miss by the wait limit
/// (`KILN_MODULE_CACHE_WAIT_MS`, here 200 ms) at most; the miss then
/// builds the module from its source and succeeds.
#[test]
fn stuck_holder_falls_back() {
    let Some(d) = setup("stuck") else { return };
    if !locks_exclude(scratch_base()) {
        eprintln!("advisory locks do not exclude here; skipping");
        return;
    }
    let e = emptied_entry(&d);
    let held = hold_lock(&e);
    let o = Command::new(kilnpp())
        .args(["-std=c++20", "--sysroot=sys", "-stdlib=libc++", "-fmodules-cache-path=cache"])
        .args(["-v", "-c", "c.cpp", "-o", "c.o"])
        .current_dir(&d)
        .env("KILN_MODULE_CACHE_WAIT_MS", "200")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    let r = remarks(&err);
    assert!(r[0].starts_with("waiting for another compile building 'std.compat'"), "{r:?}");
    assert!(r[1].starts_with("gave up waiting for '"), "{r:?}");
    assert!(r[1].ends_with("std.compat.lock'; building 'std.compat' from its source"), "{r:?}");
    // Built from its source, `std.compat` imported `std` through the
    // cache; its own entry is untouched, still a miss and still held.
    assert!(r[2].starts_with("building 'std' into"), "{r:?}");
    assert_eq!(names(&e), ["std.compat.lock", "std.compat.pcm", "std.pcm", "std.stamp"]);
    drop(held);
    ok(&d, &["-fmodules-cache-path=cache", "-fsyntax-only", "c.cpp"]);
    check_settled(&d, "cache");
}

/// WP-1074: a lock file a killed compile left in a valid entry is removed
/// by the next hit.
#[test]
fn hit_removes_a_stale_lock_file() {
    let Some(d) = setup("stale-lock") else { return };
    ok(&d, &["-fmodules-cache-path=cache", "-fsyntax-only", "c.cpp"]);
    let e = entries(&d.join("cache")).remove(0);
    std::fs::write(e.join("std.compat.lock"), "").unwrap();
    std::fs::write(e.join("std.lock"), "").unwrap();
    let r = remarks(&ok(&d, &["-v", "-fmodules-cache-path=cache", "-fsyntax-only", "c.cpp"]));
    assert!(r.iter().all(|l| l.starts_with("using")), "{r:?}");
    check_settled(&d, "cache");
}

#[test]
fn unwritable_cache_falls_back() {
    let Some(d) = setup("unwritable") else { return };
    // A cache root below a regular file cannot be created (permissions
    // would not stop root, which CI may run as).
    std::fs::write(d.join("file"), "").unwrap();
    let r = remarks(&ok(&d, &["-v", "-fmodules-cache-path=file/cache", "-c", "u.cpp"]));
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(r[0].starts_with("cannot create '"), "{r:?}");
    assert!(r[0].ends_with("; building 'std' from its source"), "{r:?}");
    // Silently without `-v`.
    assert_eq!(ok(&d, &["-fmodules-cache-path=file/cache", "-c", "u.cpp"]), "");
}

#[test]
fn location_and_switches() {
    let Some(d) = setup("where") else { return };
    // `$XDG_CACHE_HOME/kiln/modules` by default.
    ok(&d, &["-fsyntax-only", "u.cpp"]);
    assert_eq!(entries(&d.join("xdg/kiln/modules")).len(), 1);
    // Then `$HOME/.cache/kiln/modules`.
    let o = Command::new(kilnpp())
        .args(["-std=c++20", "--sysroot=sys", "-stdlib=libc++", "-fsyntax-only", "u.cpp"])
        .current_dir(&d)
        .env_remove("XDG_CACHE_HOME")
        .env("HOME", d.join("home"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(entries(&d.join("home/.cache/kiln/modules")).len(), 1);
    // Off: `-fno-kiln-module-cache`, or an empty `-fmodules-cache-path=`.
    let r = remarks(&ok(&d, &["-v", "-fno-kiln-module-cache", "-fsyntax-only", "u.cpp"]));
    assert!(r.is_empty(), "{r:?}");
    let r = remarks(&ok(&d, &["-v", "-fmodules-cache-path=", "-fsyntax-only", "u.cpp"]));
    assert!(r.is_empty(), "{r:?}");
    ok(&d, &["-fno-kiln-module-cache", "-fmodules-cache-path=off", "-fsyntax-only", "u.cpp"]);
    assert!(!d.join("off").exists());
    // A module file given on the command line wins; no cache is consulted.
    ok(
        &d,
        &["--precompile", "-x", "c++-module", "sys/usr/share/libc++/v1/std.cppm", "-o", "s.pcm"],
    );
    let r = remarks(&ok(
        &d,
        &["-v", "-fmodules-cache-path=given", "-fmodule-file=std=s.pcm", "-fsyntax-only", "u.cpp"],
    ));
    assert!(r.is_empty(), "{r:?}");
    assert!(!d.join("given").exists());
}

#[test]
fn print_file_name_finds_the_manifest() {
    let Some(d) = setup("json") else { return };
    // setup() checked the miniature; the real toolchain's manifest, when
    // there is one, names a std.cppm that exists.
    let o = Command::new(kilnpp())
        .args(["-stdlib=libc++", "-print-file-name=libc++.modules.json"])
        .current_dir(&d)
        .output()
        .unwrap();
    let printed = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
    if printed.is_absolute() {
        let text = std::fs::read_to_string(&printed).unwrap();
        let at = text.find("\"source-path\"").expect("a source-path entry");
        let rest = &text[at + "\"source-path\"".len()..];
        let rel = rest.split('"').nth(1).unwrap();
        assert!(printed.parent().unwrap().join(rel).is_file(), "{rel} from {}", printed.display());
    }
}

const DAY: u64 = 24 * 60 * 60;

/// Sets the modification time of the file `f` to `secs` seconds ago.
fn age_file(f: &Path, secs: u64) {
    let t = std::time::SystemTime::now() - std::time::Duration::from_secs(secs);
    std::fs::File::options().write(true).open(f).unwrap().set_modified(t).unwrap();
}

/// How long ago the file `f` was modified, in seconds.
fn age_of(f: &Path) -> u64 {
    let t = std::fs::metadata(f).unwrap().modified().unwrap();
    std::time::SystemTime::now().duration_since(t).map_or(0, |d| d.as_secs())
}

/// A made-up entry `<root>/<key>` whose module file and stamp were last
/// written `secs` seconds ago.
fn fake_entry(root: &Path, key: &str, secs: u64) -> PathBuf {
    let e = root.join(key);
    std::fs::create_dir_all(&e).unwrap();
    for f in ["std.pcm", "std.stamp"] {
        std::fs::write(e.join(f), "old").unwrap();
        age_file(&e.join(f), secs);
    }
    e
}

/// WP-1050 (spec/driver.md "Module cache", spec/modules.md §11.12
/// "Pruning"): as clang prunes its module cache. The first use creates
/// `modules.timestamp` and prunes nothing; once it is older than the
/// interval (7 days), a compile updates it and removes every other entry
/// unused for longer than 31 days, but not one whose lock another compile
/// holds, nor anything in the root that is not an entry, nor anything a
/// link there points to. A hit notes its use on the stamp (not on the
/// module file); within the interval nothing is scanned.
#[test]
fn prune_removes_unused_entries() {
    let Some(d) = setup("prune") else { return };
    let root = d.join("cache");
    let args = ["-v", "-fmodules-cache-path=cache", "-fsyntax-only", "u.cpp"];
    let r = remarks(&ok(&d, &args));
    assert!(r.iter().all(|l| !l.starts_with("pruning")), "{r:?}");
    let ts = root.join("modules.timestamp");
    assert!(ts.is_file());
    let own = entries(&root).remove(0);
    let old = fake_entry(&root, &"a".repeat(32), 40 * DAY);
    std::fs::write(old.join("std.pcm.tmp.42"), "partial").unwrap();
    age_file(&old.join("std.pcm.tmp.42"), 40 * DAY);
    let young = fake_entry(&root, &"b".repeat(32), DAY);
    let other = fake_entry(&root, "not-an-entry", 40 * DAY);
    let held = fake_entry(&root, &"c".repeat(32), 40 * DAY);
    let lock = locks_exclude(scratch_base()).then(|| hold_lock(&held));
    let outside = fake_entry(&d, "outside", 40 * DAY);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, root.join("d".repeat(32))).unwrap();
    // This compile's own entry, unused as long, is kept: its hit notes
    // the use first.
    age_file(&own.join("std.stamp"), 40 * DAY);
    age_file(&own.join("std.pcm"), 40 * DAY);
    // Within the interval: nothing scanned.
    age_file(&ts, 6 * DAY);
    let r = remarks(&ok(&d, &args));
    assert!(r.iter().all(|l| !l.starts_with("pruning")), "{r:?}");
    assert!(old.is_dir() && age_of(&ts) >= 6 * DAY);
    assert!(age_of(&own.join("std.stamp")) < 60, "a hit notes its use");
    assert!(age_of(&own.join("std.pcm")) >= 40 * DAY, "the module file is not touched");
    // A week later: pruned once.
    age_file(&own.join("std.stamp"), 40 * DAY);
    age_file(&ts, 8 * DAY);
    let r = remarks(&ok(&d, &args));
    assert!(r.contains(&format!("pruning '{}'", root.display())), "{r:?}");
    let removed: Vec<&String> = r.iter().filter(|l| l.starts_with("removed")).collect();
    let mut want = vec![format!("removed unused '{}'", old.display())];
    if lock.is_none() {
        // Where locks do not exclude, a held lock keeps nothing.
        want.push(format!("removed unused '{}'", held.display()));
    }
    let mut removed: Vec<String> = removed.into_iter().cloned().collect();
    removed.sort();
    assert_eq!(removed, want, "{r:?}");
    assert!(!old.exists());
    assert!(age_of(&ts) < 60);
    assert_eq!(names(&young), ["std.pcm", "std.stamp"]);
    assert_eq!(names(&other), ["std.pcm", "std.stamp"]);
    assert_eq!(names(&outside), ["std.pcm", "std.stamp"]);
    assert_eq!(names(&own), ["std.pcm", "std.stamp"]);
    if lock.is_some() {
        assert_eq!(names(&held), ["std.compat.lock", "std.pcm", "std.stamp"]);
    }
    assert!(r.iter().all(|l| !l.starts_with("cannot")), "{r:?}");
    // Once the holder is gone, the next pruning removes it.
    if lock.is_some() {
        drop(lock);
        age_file(&ts, 8 * DAY);
        let r = remarks(&ok(&d, &args));
        assert!(r.contains(&format!("removed unused '{}'", held.display())), "{r:?}");
    }
    assert!(!held.exists() && young.is_dir() && outside.is_dir());
}

/// WP-1050: `-fmodules-prune-interval=` and `-fmodules-prune-after=` as in
/// clang: seconds, 0 for either turns pruning off, an invalid value is an
/// error; `--help` lists both.
#[test]
fn prune_flags() {
    let Some(d) = setup("prune-flags") else { return };
    let root = d.join("cache");
    let base = ["-v", "-fmodules-cache-path=cache", "-fsyntax-only", "u.cpp"];
    ok(&d, &base);
    let ts = root.join("modules.timestamp");
    let old = fake_entry(&root, &"a".repeat(32), 40 * DAY);
    age_file(&ts, 8 * DAY);
    for off in ["-fmodules-prune-interval=0", "-fmodules-prune-after=0"] {
        let r = remarks(&ok(&d, &[&base[..], &[off]].concat()));
        assert!(r.iter().all(|l| !l.starts_with("pruning")), "{off}: {r:?}");
        assert!(old.is_dir() && age_of(&ts) >= 8 * DAY, "{off}");
    }
    // Two minutes since the last pruning, an hour since the last use:
    // within the default interval, but not within these.
    age_file(&ts, 120);
    age_file(&old.join("std.pcm"), 7200);
    age_file(&old.join("std.stamp"), 7200);
    let r = remarks(&ok(&d, &base));
    assert!(r.iter().all(|l| !l.starts_with("pruning")), "{r:?}");
    let short = ["-fmodules-prune-interval=60", "-fmodules-prune-after=3600"];
    let r = remarks(&ok(&d, &[&base[..], &short].concat()));
    assert!(r.contains(&format!("removed unused '{}'", old.display())), "{r:?}");
    assert!(!old.exists());
    // clang's `unsigned` values.
    let o = run(&d, &["-fmodules-prune-after=-1", "-fsyntax-only", "u.cpp"]);
    assert_ne!(o.code, 0);
    assert!(
        o.stderr.contains("invalid integral value '-1' in '-fmodules-prune-after=-1'"),
        "{}",
        o.stderr
    );
    let help = Command::new(kilnpp()).arg("--help").output().unwrap();
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(help.contains("-fmodules-prune-interval=<seconds>"), "{help}");
    assert!(help.contains("-fmodules-prune-after=<seconds>"), "{help}");
}

fn strip_discard_marks(dump: &str) -> String {
    let mut out = String::with_capacity(dump.len());
    for line in dump.lines() {
        if !line.contains(" discarded-only=") && !line.starts_with("census-discarded-only-") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// `-fkiln-discard-marks=on|off` and the hidden two-pass switches
/// `-fkiln-discard-trials-log=` / `-fkiln-discard-trials-skip=` are outside an
/// implicit module's cache key (spec/driver.md, spec/ast.md §18.14.14,
/// WP-5473): a cache entry built with either polarity is reused by the other
/// (and by the two-pass switches) with no rebuild, and the `=on` and `=off`
/// dumps match once discarded-only lines are stripped.
#[test]
fn discard_marks_outside_module_cache_key() {
    let Some(d) = setup("discard-marks") else { return };
    std::fs::write(
        d.join("u.cpp"),
        "import std;\n\
         template <bool B, class T = void> struct enable_if {};\n\
         template <class T> struct enable_if<true, T> { using type = T; };\n\
         struct OkTag { static constexpr bool ok = true; };\n\
         struct BadTag { static constexpr bool ok = false; };\n\
         template <class T, class = typename enable_if<T::ok>::type>\n\
         int pick(T) { return std::answer(); }\n\
         inline int pick(...) { return 0; }\n\
         int main() { return pick(OkTag{}) + pick(BadTag{}) == 42 ? 0 : 1; }\n",
    )
    .unwrap();

    let run_cached = |cache: &str, mode_flag: &str| {
        let cache_flag = format!("-fmodules-cache-path={cache}");
        ok_out(
            &d,
            &[
                "--target=aarch64-unknown-linux-gnu",
                "-v",
                &cache_flag,
                "-fkiln-written-ref-keys",
                mode_flag,
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "u.cpp",
            ],
        )
    };

    // Order 1: build cache with =on, then hit with =off, -log=, and -skip=.
    let on1 = run_cached("cache-on-first", "-fkiln-discard-marks=on");
    let r = remarks(&on1.stderr);
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(r[0].starts_with("building 'std' into '"), "{r:?}");
    assert!(
        on1.stdout.contains(" discarded-only="),
        "expected discarded-only lines with =on:\n{}",
        on1.stdout
    );
    let e1 = entries(&d.join("cache-on-first"));
    assert_eq!(e1.len(), 1, "{e1:?}");
    let want_use1 = format!("using '{}' for 'std'", e1[0].join("std.pcm").display());

    let off1 = run_cached("cache-on-first", "-fkiln-discard-marks=off");
    let r = remarks(&off1.stderr);
    assert_eq!(r, [want_use1.as_str()], "{r:?}");
    assert!(r.iter().all(|l| !l.starts_with("building ")), "{r:?}");
    assert!(!off1.stdout.contains(" discarded-only="), "{}", off1.stdout);
    assert!(!off1.stdout.contains("census-discarded-only-"), "{}", off1.stdout);
    assert_eq!(strip_discard_marks(&on1.stdout), off1.stdout);
    assert_eq!(entries(&d.join("cache-on-first")).len(), 1);

    let log_path = d.join("trials.log");
    let log_flag = format!("-fkiln-discard-trials-log={}", log_path.display());
    let skip_flag = format!("-fkiln-discard-trials-skip={}", log_path.display());
    let log_run = run_cached("cache-on-first", &log_flag);
    let r = remarks(&log_run.stderr);
    assert_eq!(r, [want_use1.as_str()], "{r:?}");
    assert!(r.iter().all(|l| !l.starts_with("building ")), "{r:?}");
    assert!(log_path.is_file(), "expected -fkiln-discard-trials-log= to write log");
    let log_text = std::fs::read_to_string(&log_path).unwrap();
    assert!(!log_text.is_empty(), "expected non-empty trials log");

    let skip_run = run_cached("cache-on-first", &skip_flag);
    let r = remarks(&skip_run.stderr);
    assert_eq!(r, [want_use1.as_str()], "{r:?}");
    assert!(r.iter().all(|l| !l.starts_with("building ")), "{r:?}");
    assert_eq!(entries(&d.join("cache-on-first")).len(), 1);

    // Order 2: fresh empty cache built with =off, then hit with =on.
    let off2 = run_cached("cache-off-first", "-fkiln-discard-marks=off");
    let r = remarks(&off2.stderr);
    assert_eq!(r.len(), 1, "{r:?}");
    assert!(r[0].starts_with("building 'std' into '"), "{r:?}");
    assert!(!off2.stdout.contains(" discarded-only="), "{}", off2.stdout);
    assert!(!off2.stdout.contains("census-discarded-only-"), "{}", off2.stdout);
    let e2 = entries(&d.join("cache-off-first"));
    assert_eq!(e2.len(), 1, "{e2:?}");
    let want_use2 = format!("using '{}' for 'std'", e2[0].join("std.pcm").display());

    let on2 = run_cached("cache-off-first", "-fkiln-discard-marks=on");
    let r = remarks(&on2.stderr);
    assert_eq!(r, [want_use2.as_str()], "{r:?}");
    assert!(r.iter().all(|l| !l.starts_with("building ")), "{r:?}");
    assert!(
        on2.stdout.contains(" discarded-only="),
        "expected discarded-only lines with =on:\n{}",
        on2.stdout
    );
    assert_eq!(strip_discard_marks(&on2.stdout), off2.stdout);
    assert_eq!(entries(&d.join("cache-off-first")).len(), 1);
}
