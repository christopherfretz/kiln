//! WP-917: module files (spec/modules.md §11) end to end through `kiln++`:
//! `--precompile`, `-fmodule-output`, the three ways an importer finds a
//! module file, determinism, and the mismatch and corrupt-file
//! diagnostics (a damaged module file is always a diagnostic, never a
//! crash).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn kiln(dir: &Path, args: &[&str]) -> Out {
    let o: Output = Command::new(kilnpp())
        .arg("-std=c++20")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    Out { code: o.status.code().unwrap_or(-1), stdout, stderr }
}

fn ok(dir: &Path, args: &[&str]) {
    let o = kiln(dir, args);
    assert_eq!(o.code, 0, "kiln++ {args:?}:\n{}", o.stderr);
}

const M: &str = "export module m;\nexport int f() { return 41; }\n\
                 export inline int g() { return 1; }\n";
const USE: &str = "import m;\nint main() { return f() + g() == 42 ? 0 : 1; }\n";

/// A directory holding `m.cppm`, `u.cpp` and `m.pcm` (`--precompile`).
fn setup(name: &str) -> scratch::ScratchDir {
    let d = scratch(name);
    std::fs::write(d.join("m.cppm"), M).unwrap();
    std::fs::write(d.join("u.cpp"), USE).unwrap();
    ok(&d, &["--precompile", "m.cppm", "-o", "m.pcm"]);
    d
}

#[test]
fn precompile_is_deterministic_and_importable() {
    let d = setup("precompile");
    let a = std::fs::read(d.join("m.pcm")).unwrap();
    assert!(a.starts_with(b"KILNBMI\0"), "magic");
    ok(&d, &["--precompile", "m.cppm", "-o", "m2.pcm"]);
    assert_eq!(a, std::fs::read(d.join("m2.pcm")).unwrap(), "same input, same bytes");
    // Without -o: `<stem>.pcm` in the working directory. (The capsule
    // records the source's path as spelled, so it differs from m.pcm.)
    std::fs::create_dir_all(d.join("sub")).unwrap();
    ok(&d.join("sub"), &["--precompile", "../m.cppm"]);
    assert!(d.join("sub/m.pcm").is_file());
    ok(&d, &["-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
    ok(&d, &["-fsyntax-only", "-fprebuilt-module-path=sub", "u.cpp"]);
    // Part A: a module source given for the module still works.
    ok(&d, &["-fsyntax-only", "-fmodule-file=m=m.cppm", "u.cpp"]);
    // The nameless form reads the name from the file, with clang's warning.
    let o = kiln(&d, &["-fsyntax-only", "-fmodule-file=m.pcm", "u.cpp"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        o.stderr.lines().next().unwrap_or(""),
        "warning: the form '-fmodule-file=<BMI-path>' is deprecated for standard C++ named \
         modules;consider to use '-fmodule-file=<module-name>=<BMI-path>' instead \
         [-Weager-load-cxx-named-modules]"
    );
}

#[test]
fn capsule_replay_preserves_both_include_path_spellings() {
    let d = scratch("capsule-include-path-spellings");
    std::fs::create_dir_all(d.join("inc/sub")).unwrap();
    std::fs::write(
        d.join("inc/sub/names.h"),
        "inline constexpr const char *gcc_path = __builtin_FILE();\n\
         inline constexpr const char *clang_path = __FILE__;\n",
    )
    .unwrap();
    std::fs::write(
        d.join("m.cppm"),
        "module;\n#include <sub//names.h>\nexport module m;\n\
         export constexpr const char *gcc_name() { return gcc_path; }\n\
         export constexpr const char *clang_name() { return clang_path; }\n",
    )
    .unwrap();
    std::fs::write(
        d.join("u.cpp"),
        "import m;\n\
         static_assert(__builtin_strcmp(gcc_name(), \"inc//sub//names.h\") == 0);\n\
         static_assert(__builtin_strcmp(clang_name(), \"inc/sub//names.h\") == 0);\n",
    )
    .unwrap();
    let gcc = "-fkiln-source-path-style=gcc";
    let replay = "-fno-kiln-bmi-image";
    ok(&d, &[gcc, replay, "-Iinc//", "--precompile", "m.cppm", "-o", "m.pcm"]);
    ok(&d, &[gcc, replay, "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
}

#[test]
fn module_output_object_and_link() {
    let d = setup("output");
    std::fs::create_dir_all(d.join("x")).unwrap();
    // `-fmodule-output` with -c -o: the object's path with `.pcm`.
    ok(&d, &["-c", "m.cppm", "-fmodule-output", "-o", "x/m.o"]);
    assert_eq!(
        std::fs::read(d.join("m.pcm")).unwrap(),
        std::fs::read(d.join("x/m.pcm")).unwrap(),
        "-fmodule-output writes what --precompile writes"
    );
    ok(&d, &["-c", "m.cppm", "-fmodule-output=x/other.pcm", "-o", "x/m2.o"]);
    assert!(d.join("x/other.pcm").is_file());
    // A module file is a compile input: its object is the interface's.
    ok(&d, &["-c", "m.pcm", "-o", "x/from-pcm.o"]);
    ok(&d, &["-c", "-fmodule-file=m=x/m.pcm", "u.cpp", "-o", "x/u.o"]);
    ok(&d, &["x/from-pcm.o", "x/u.o", "-o", "x/a.out"]);
    let st = Command::new(d.join("x/a.out")).status().unwrap();
    assert!(st.success(), "two-step program: {st}");
}

#[test]
fn non_module_inputs() {
    let d = scratch("nonmodule");
    std::fs::write(d.join("p.cpp"), "int f() { return 0; }\n").unwrap();
    let o = kiln(&d, &["-c", "p.cpp", "-fmodule-output", "-o", "p.o"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stderr.contains("warning: argument unused during compilation: '-fmodule-output'"),
        "{}",
        o.stderr
    );
    assert!(!d.join("p.pcm").exists());
    let o = kiln(&d, &["--precompile", "p.cpp", "-o", "p.pcm"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert!(
        o.stderr.contains("error: --precompile requires a module interface or partition unit"),
        "{}",
        o.stderr
    );
    // A `.pcm` that is not a module file.
    std::fs::write(d.join("fake.pcm"), "int x;\n").unwrap();
    let o = kiln(&d, &["-c", "fake.pcm", "-o", "fake.o"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert!(o.stderr.contains("fatal error: 'fake.pcm' is not a kiln module file"), "{}", o.stderr);
}

#[test]
fn mismatch_diagnostics() {
    let d = setup("mismatch");
    let o = kiln(&d, &["-std=c++23", "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert!(
        o.stderr.contains(
            "error: module file 'm.pcm' was built with '-std=c++20' but the current \
             compilation uses '-std=c++23'"
        ),
        "{}",
        o.stderr
    );
    assert!(
        o.stderr.contains(
            "fatal error: module file 'm.pcm' cannot be loaded due to a configuration \
             mismatch with the current compilation"
        ),
        "{}",
        o.stderr
    );
    let o = kiln(&d, &["-fno-exceptions", "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert!(o.stderr.contains("'-fexceptions' but the current compilation uses '-fno-exceptions'"));
    let o = kiln(&d, &["-fsyntax-only", "-fmodule-file=m=missing.pcm", "u.cpp"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert!(o.stderr.contains("fatal error: module file 'missing.pcm' not found"), "{}", o.stderr);
    std::fs::write(d.join("n.cpp"), "import n;\n").unwrap();
    let o = kiln(&d, &["-fsyntax-only", "-fmodule-file=n=m.pcm", "n.cpp"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert!(
        o.stderr.contains("fatal error: module file 'm.pcm' holds module 'm', not 'n'"),
        "{}",
        o.stderr
    );
    // A clang module file is recognised and refused.
    let clang = Command::new("clang++-19")
        .args(["-std=c++20", "--precompile", "m.cppm", "-o", "clang.pcm"])
        .current_dir(&d)
        .stderr(Stdio::null())
        .status();
    if clang.is_ok_and(|s| s.success()) {
        let o = kiln(&d, &["-fsyntax-only", "-fmodule-file=m=clang.pcm", "u.cpp"]);
        assert_eq!(o.code, 1, "{}", o.stderr);
        assert!(o.stderr.contains("'clang.pcm' was built by clang"), "{}", o.stderr);
    }
}

#[test]
fn damaged_module_files_are_diagnosed() {
    let d = setup("damaged");
    let good = std::fs::read(d.join("m.pcm")).unwrap();
    let n = good.len();
    let mut cases: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..16 {
        let cut = [0, 1, 7, 8, 12, 13, n / 2, n - 1].get(i).copied().unwrap_or(i * n / 16);
        cases.push((format!("truncated to {cut}"), good[..cut].to_vec()));
    }
    for i in 0..24 {
        let at = if i < 8 { i * 2 } else { i * n / 24 };
        let mut b = good.clone();
        b[at] ^= 0x5a;
        cases.push((format!("byte {at} flipped"), b));
    }
    for (what, bytes) in cases {
        std::fs::write(d.join("bad.pcm"), &bytes).unwrap();
        let o = kiln(&d, &["-fsyntax-only", "-fmodule-file=m=bad.pcm", "u.cpp"]);
        assert_eq!(o.code, 1, "{what}: {}", o.stderr);
        assert!(o.stderr.contains("fatal error: "), "{what}: {}", o.stderr);
    }
}

// --- WP-985: kind 2 (spec/modules.md §11.11) ---------------------------

/// A module whose constants take real work to evaluate.
const CM: &str = "export module cm;\n\
                  constexpr int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }\n\
                  export constexpr int F = fib(21);\n\
                  static_assert(fib(19) == 4181);\n\
                  export struct P { int a; double b; };\n\
                  export constexpr P p{3, 2.5};\n\
                  export constexpr bool B = F > 10;\n\
                  export enum class E { a = 3, b };\n\
                  export constexpr E e = E::b;\n\
                  export constexpr const int *np = nullptr;\n";
const CUSE: &str = "import cm;\n\
                    static_assert(F == 10946 && p.a == 3 && p.b == 2.5 && B);\n\
                    static_assert(e == E::b && np == nullptr);\n\
                    int main() { return F == 10946 ? 0 : 1; }\n";

/// The `"loc"` and `"steps"` of each evaluation in a `-fconstexpr-report`.
fn report(path: &Path) -> Vec<(String, u64)> {
    let text = std::fs::read_to_string(path).unwrap();
    let field = |l: &str, k: &str| -> Option<String> {
        let at = l.find(&format!("\"{k}\":"))? + k.len() + 3;
        let rest = &l[at..];
        let end = rest.find([',', '}'])?;
        Some(rest[..end].trim_matches('"').to_owned())
    };
    text.lines()
        .filter_map(|l| Some((field(l, "loc")?, field(l, "steps")?.parse().ok()?)))
        .collect()
}

fn setup_cm(name: &str) -> scratch::ScratchDir {
    let d = scratch(name);
    std::fs::write(d.join("cm.cppm"), CM).unwrap();
    std::fs::write(d.join("u.cpp"), CUSE).unwrap();
    d
}

/// Kind 2 carries the module's constant results: an importer of the
/// kind-2 file runs none of the module's evaluations (no report line
/// for `cm.cppm`), one of the kind-1 file runs them all again. Both
/// files are deterministic and `-v` says which kind was written.
#[test]
fn kind2_carries_constant_results() {
    let d = setup_cm("kind2");
    let o = kiln(&d, &["-v", "--precompile", "cm.cppm", "-o", "cm2.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stderr.contains("note: wrote module file 'cm2.pcm' as kind 2, carrying "),
        "{}",
        o.stderr
    );
    assert!(!o.stderr.contains("warning"), "{}", o.stderr);
    let o = kiln(&d, &["-v", "-fkiln-bmi-kind=1", "--precompile", "cm.cppm", "-o", "cm1.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("as kind 1, as -fkiln-bmi-kind=1 requests"), "{}", o.stderr);
    let (one, two) =
        (std::fs::read(d.join("cm1.pcm")).unwrap(), std::fs::read(d.join("cm2.pcm")).unwrap());
    assert_eq!((one[12], two[12]), (1, 2), "kind bytes");
    ok(&d, &["--precompile", "cm.cppm", "-o", "cm2b.pcm"]);
    assert_eq!(two, std::fs::read(d.join("cm2b.pcm")).unwrap(), "kind 2 is deterministic");

    for k in ["1", "2"] {
        let r = format!("r{k}.json");
        let m = format!("-fmodule-file=cm=cm{k}.pcm");
        ok(&d, &["-fsyntax-only", &m, &format!("-fconstexpr-report={r}"), "u.cpp"]);
        let lines = report(&d.join(&r));
        let module: Vec<_> = lines.iter().filter(|(l, _)| l.starts_with("cm.cppm:")).collect();
        let steps: u64 = module.iter().map(|(_, s)| s).sum();
        if k == "1" {
            assert!(module.len() >= 6 && steps > 10_000, "kind 1 re-evaluates: {lines:?}");
        } else {
            assert!(module.is_empty(), "kind 2 re-evaluated: {lines:?}");
        }
    }
    // The program built against each kind runs.
    for k in ["1", "2"] {
        let m = format!("-fmodule-file=cm=cm{k}.pcm");
        let exe = format!("u{k}");
        ok(&d, &[&m, "-c", "cm.cppm", "-o", "cm.o"]);
        ok(&d, &[&m, "u.cpp", "cm.o", "-o", &exe]);
        let st = Command::new(d.join(&exe)).status().unwrap();
        assert!(st.success(), "kind {k} program");
    }
    // A `.pcm` main input of kind 2 compiles too.
    ok(&d, &["-c", "cm2.pcm", "-o", "cm2.o"]);
}

/// A module with nothing to carry is written as kind 1, with the reason.
#[test]
fn kind2_falls_back_to_kind1() {
    let d = scratch("kind2-fallback");
    std::fs::write(d.join("m.cppm"), M).unwrap();
    let o = kiln(&d, &["-v", "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("as kind 1: no constant result to carry"), "{}", o.stderr);
    assert_eq!(std::fs::read(d.join("m.pcm")).unwrap()[12], 1);
    let o = kiln(&d, &["-fkiln-bmi-kind=3", "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
}

/// WP-4563, WP-4655, WP-5557 (10 and 11), WP-5556 (12), WP-6087 (17), WP-5792
/// (30), WP-5906 (31), WP-5944 (32), WP-6345 (33), WP-5584 and WP-5751 (34). The importer
/// validates older constant sections and re-evaluates their source under the
/// current policy.
#[test]
fn old_evaluation_policies_recompute_capsule_constants() {
    use kiln_pp::bmi;

    let d = scratch("old-nttp-deduction-constants");
    std::fs::write(d.join("m.cppm"), "export module m;\nexport constexpr int value = 1;\n")
        .unwrap();
    std::fs::write(d.join("u.cpp"), "import m;\nstatic_assert(value == 0);\n").unwrap();
    ok(&d, &["--precompile", "m.cppm", "-o", "m.pcm"]);
    let mut capsule = bmi::read_file(&d.join("m.pcm")).unwrap();
    let source = capsule.files.iter_mut().find(|f| f.path == "m.cppm").unwrap();
    // Keep source offsets unchanged while making its value differ from
    // the carried result.
    source.text = source.text.replace("value = 1", "value = 0");
    std::fs::write(d.join("m.pcm"), bmi::write(&capsule)).unwrap();
    let args = &["-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"];
    let fresh = kiln(&d, args);
    assert_eq!(fresh.code, 1, "the importer should use the cached value: {}", fresh.stderr);
    assert!(fresh.stderr.contains("static assertion failed"), "{}", fresh.stderr);

    for version in [7u32, 8, 9, 10, 11, 12, 17, 28, 30, 31, 32, 33, 34] {
        let constants = capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_CONSTS).unwrap();
        assert_eq!(&constants.bytes[..4], &u32::MAX.to_le_bytes());
        constants.bytes[4..8].copy_from_slice(&version.to_le_bytes());
        std::fs::write(d.join("m.pcm"), bmi::write(&capsule)).unwrap();
        ok(&d, args);
    }
}

/// [basic.link]/8, WP-5751. Constants of version 34 can come from a friend
/// without the earlier block-scope declaration of its function, whose
/// `nothrow` a `noexcept` reads: the importer evaluates them again. The old
/// section is the one of a module of the same length without the declaration.
/// Under the current version it is used and gives the old values, which shows
/// that the version alone refuses it.
#[test]
fn constants_with_older_redeclaration_chains_are_recomputed() {
    use kiln_pp::bmi;
    let block = "__attribute__((nothrow)) int h(A);";
    let d = scratch("constants-old-chains");
    for (file, value) in [("linked.cpp", 2), ("old.cpp", 1)] {
        std::fs::write(
            d.join(file),
            format!("import m;\nstatic_assert(n == {value} && e == {value});\nint a[n], b[e];\n"),
        )
        .unwrap();
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let build = |body: &str| {
            std::fs::write(
                d.join("m.cppm"),
                format!(
                    "export module m;\nexport struct A {{}};\nexport inline void f() {{ {body} }}\n\
                     export struct S : A {{ friend int h(A); }};\n\
                     export inline constexpr int n = noexcept(h(S())) ? 2 : 1;\n\
                     export enum E {{ e = noexcept(h(S())) ? 2 : 1 }};\n"
                ),
            )
            .unwrap();
            ok(&d, &[compat, "--precompile", "m.cppm", "-o", "m.pcm"]);
            bmi::read_file(&d.join("m.pcm")).unwrap()
        };
        let constants =
            build(&" ".repeat(block.len())).section(bmi::SECTION_CONSTS).unwrap().to_vec();
        let mut program = build(block);
        let linked = [compat, "-fsyntax-only", "-fmodule-file=m=m.pcm", "linked.cpp"];
        let old = [compat, "-fsyntax-only", "-fmodule-file=m=m.pcm", "old.cpp"];
        ok(&d, &linked);
        let current = u32::from_le_bytes(constants[4..8].try_into().unwrap());
        assert!(current > 34);
        for version in [34, current] {
            let s = program.sections.iter_mut().find(|s| s.tag == bmi::SECTION_CONSTS).unwrap();
            s.bytes.clone_from(&constants);
            s.bytes[4..8].copy_from_slice(&version.to_le_bytes());
            std::fs::write(d.join("m.pcm"), bmi::write(&program)).unwrap();
            let (good, bad) = if version == 34 { (&linked, &old) } else { (&old, &linked) };
            ok(&d, good);
            let o = kiln(&d, bad);
            assert_eq!(o.code, 1, "{compat} {version}: {}", o.stderr);
            assert!(o.stderr.contains("static assertion failed"), "{}", o.stderr);
        }
    }
}

/// WP-5584. A module file of an older kiln holds 6 and 3 for `index` and
/// `read`: an index into an array of unknown bound did not fold, and `d` had
/// the value of the end of the unit. They are computed again, also when the
/// declaration image is refused and the source replayed. That gives `read`
/// the 3 again, clang's is 4: an importer folds `d` of a replayed module with
/// `late` defined, as at level 19 the module itself does.
#[test]
fn constants_from_before_the_declaration_verdict_are_recomputed() {
    use kiln_pp::bmi;
    let d = scratch("declaration-verdict-constants");
    let now = "export module m;\nexport extern \"C++\" const int ar[];\n\
               export constexpr int index = __builtin_constant_p(&ar[2] - ar) ? 5 : 6;\n\
               export constexpr int late(int x);\nexport inline const double d = late(4);\n\
               export constexpr int late(int x) { return x + 1; }\n\
               export constexpr int read = __builtin_constant_p(d) ? 3 : 4;\n";
    // The same offsets, with the older kiln's values.
    let old = now.replace("? 5 : 6", "? 6 : 6").replace("? 3 : 4", "? 3 : 3");
    let user = |index: u32, read: u32| {
        format!(
            "import m;\nchar a[index], b[read];\nstatic_assert(sizeof a == {index} && sizeof b == {read});\n"
        )
    };
    std::fs::write(d.join("now.cpp"), user(5, 4)).unwrap();
    std::fs::write(d.join("old.cpp"), user(6, 3)).unwrap();
    std::fs::write(d.join("again.cpp"), user(5, 3)).unwrap();
    for image in [&[][..], &["-v", "-fkiln-bmi-image"]] {
        let run = |args: &[&str]| {
            let o = kiln(&d, &[&["-fclang-compat=22"], image, args].concat());
            assert_eq!(o.code, 0, "{args:?}: {}", o.stderr);
            o
        };
        let import = |file: &str| run(&["-fsyntax-only", "-fmodule-file=m=m.pcm", file]);
        std::fs::write(d.join("m.cppm"), now).unwrap();
        run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
        import("now.cpp");

        std::fs::write(d.join("m.cppm"), &old).unwrap();
        run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
        let mut capsule = bmi::read_file(&d.join("m.pcm")).unwrap();
        capsule.files.iter_mut().find(|f| f.path == "m.cppm").unwrap().text = now.into();
        let mut write = |tag, at: usize, version: Option<u32>| {
            let s = capsule.sections.iter_mut().find(|s| s.tag == tag);
            if let Some(version) = version {
                s.unwrap().bytes[at..at + 4].copy_from_slice(&version.to_le_bytes());
            }
            std::fs::write(d.join("m.pcm"), bmi::write(&capsule)).unwrap();
        };
        let replayed = "replayed 'm': its declaration image version is 231";
        write(bmi::SECTION_IMAGE, 0, (!image.is_empty()).then_some(231));
        // The replay reads the stored constants.
        let o = import("old.cpp");
        assert_eq!(o.stderr.contains(replayed), !image.is_empty(), "{}", o.stderr);
        write(bmi::SECTION_CONSTS, 4, Some(34));
        let o = import("again.cpp");
        assert_eq!(o.stderr.contains(replayed), !image.is_empty(), "{}", o.stderr);
    }
}

/// [temp.dep.type]/5.4, WP-5817: a qualifier that names nothing where the
/// template is defined is looked up in the class of the importer's
/// instantiation, read from the source in the file and from its declaration
/// image.
#[test]
fn unknown_member_qualifier_from_image() {
    let source = "export module m;\n\
        int A;\n\
        export struct B2 { int d = 2; constexpr int m() const { return d; } };\n\
        export template <class T> struct C : T {\n\
        constexpr int f() const { return this->A::m(); }\n\
        constexpr const C *operator->() const { return this; }\n\
        constexpr int g(const C &c) const { return c->M::Q::m(); }\n\
        constexpr int h() const { return [this](auto a) { return this->A::d + a; }(0); }\n\
        template <class U> static constexpr bool has = requires(const C &c, U) { c.A::m(); };\n\
        template <class U> static constexpr bool no = requires(const C &c, U) { c.Zq::m(); }; };\n\
        export template <class T> constexpr int k(const T &t) { return t.A::m(); }\n";
    let user = "import m;\n\
        struct X : B2 { using A = B2; struct M { using Q = B2; }; };\n\
        constexpr C<X> c;\n\
        static_assert(c.f() == 2 && c.g(c) == 2 && c.h() == 2 && k(c) == 2);\n\
        static_assert(C<X>::has<int> && !C<X>::no<int>);\n";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for image in [false, true] {
            let d = scratch(&format!("unknown-member-qualifier-{}-{image}", &compat[15..]));
            std::fs::write(d.join("m.cppm"), source).unwrap();
            std::fs::write(d.join("u.cpp"), user).unwrap();
            let with = |rest: &[&'static str]| {
                let mut a = vec![compat];
                a.extend(image.then_some("-fkiln-bmi-image"));
                a.extend_from_slice(rest);
                a
            };
            ok(&d, &with(&["--precompile", "m.cppm", "-o", "m.pcm"]));
            let o = kiln(&d, &with(&["-v", "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]));
            assert_eq!(o.code, 0, "{compat} {image}: {}", o.stderr);
            assert_eq!(
                o.stderr.contains("imported 'm' from its declaration image"),
                image,
                "{compat}: {}",
                o.stderr
            );
        }
    }
}

/// [basic.lookup.qual.general]/2-3, WP-5792. The constants and the declaration
/// image of a kiln that kept the definition's answer have the same layout: the
/// value of a constant whose member access has a qualifier, and a destructor
/// call without its qualifier. The source in the file changes after the build
/// so that the stored answers are the old ones and a replay gives the new ones.
/// The file keeps this build's identity: another build's is refused before its
/// numbers are read (WP-5749), so this checks the numbers alone.
#[test]
fn old_member_qualifier_lookup_replays_capsule() {
    use kiln_pp::bmi;

    let source = "export module m;\n\
        export template <int I> struct Lg { static constexpr int f() { return I; } };\n\
        export struct B1 { int *p; ~B1() { *p = 1; } };\n\
        export struct B2 { int *p; ~B2() { *p = 2; } };\n\
        export namespace N { using B = Lg<1>; using D = B1; }\n\
        export struct HN { struct N { using B = Lg<2>; using D = B2; }; };\n\
        export template <class T> constexpr int h() {\n\
        struct L : T, Lg<1>, Lg<2> {}; L l{}; return l.N::B::f(); }\n\
        export constexpr int v = h<HN>();\n\
        export template <class T> void destroy(T *t) { t->N::D::~D(); }\n";
    let (new, old) = ("using B = Lg<2>; using D = B2;", "using B = Lg<1>; using D = B1;");
    let old_source = source.replace(new, old);
    assert_ne!(old_source, source);
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        for image in [false, true] {
            let d = scratch(&format!("old-member-qualifier-{}-{image}", &compat[15..]));
            std::fs::write(d.join("m.cppm"), &old_source).unwrap();
            std::fs::write(
                d.join("u.cpp"),
                "import m;\nstruct X : B1, B2, HN {};\nvoid use(X *x) { destroy(x); }\nint g = v;\n",
            )
            .unwrap();
            let with = |rest: &[&'static str]| {
                let mut a = vec![compat];
                a.extend(image.then_some("-fkiln-bmi-image"));
                a.extend_from_slice(rest);
                a
            };
            let read = with(&["-S", "-emit-llvm", "-fmodule-file=m=m.pcm", "u.cpp", "-o", "u.ll"]);
            let answers = || {
                ok(&d, &read);
                let ir = std::fs::read_to_string(d.join("u.ll")).unwrap();
                [1, 2].map(|n| {
                    (
                        ir.contains(&format!("@g = dso_local global i32 {n}")),
                        ir.contains(&format!("call void @_ZNW1m2B{n}D")),
                    )
                })
            };
            ok(&d, &with(&["--precompile", "m.cppm", "-o", "m.pcm"]));
            let mut c = bmi::read_file(&d.join("m.pcm")).unwrap();
            let file = c.files.iter_mut().find(|f| f.path == "m.cppm").unwrap();
            file.text = file.text.replace(old, new);
            std::fs::write(d.join("m.pcm"), bmi::write(&c)).unwrap();
            // The destructor pattern is stored in an image only.
            assert_eq!(answers(), [(true, image), (false, !image)], "the file's answers {compat}");
            for s in &mut c.sections {
                match s.tag {
                    bmi::SECTION_CONSTS => s.bytes[4..8].copy_from_slice(&30_u32.to_le_bytes()),
                    bmi::SECTION_IMAGE => s.bytes[..4].copy_from_slice(&277_u32.to_le_bytes()),
                    _ => {}
                }
            }
            std::fs::write(d.join("m.pcm"), bmi::write(&c)).unwrap();
            assert_eq!(answers(), [(false, false), (true, true)], "{compat} image {image}");
        }
    }
}

/// [basic.lookup.qual.general]/2-3, WP-5792. The later names of `a->A::B::m()`
/// on an array of the current instantiation: the definition leaves what it
/// does not find to the instantiation, and the stored qualifier says so. The
/// parser's note about the array is not stored, so a template restored from a
/// precompiled header's snapshot, replayed from a module file of either kind
/// or built from the declaration image answers as the textual one: the names
/// are found in the class of the instantiation (WP-5817), or are an error.
#[test]
fn array_object_member_qualifier_survives_every_route() {
    let template = |export: &str| {
        format!(
            "namespace N {{}}\n{export}struct S {{}};\n\
             {export}template <class T> struct C : T {{\n\
             int f() {{ C a[1]; return a->A::m(); }}\n\
             int n() {{ C a[1]; return a->N::Q::m(); }}\n\
             int s() {{ C a[1]; return a->S::Q::m(); }}\n\
             static constexpr int none() {{ return 1; }}\n\
             static constexpr int r() {{ return requires(C (&a)[1]) {{ a->A::m(); }}\n\
             + requires(C (&a)[1]) {{ a->N::Q::m(); }}\n\
             + requires(C (&a)[1]) {{ a->S::Q::m(); }}; }}\n}};\n"
        )
    };
    let have = "struct B { int m(); };\n\
        struct X : B { using A = B; struct N { using Q = B; }; struct S { using Q = B; }; };\n";
    // The program, and whether it has to be accepted.
    let uses = [
        (format!("{have}C<X> x;\nstatic_assert(x.none() == 1 && x.r() == 3);\n"), true),
        ("struct Y {};\nstatic_assert(C<Y>::r() == 0);\n".to_owned(), true),
        (format!("{have}int i = C<X>{{}}.f();\n"), true),
        (format!("{have}int i = C<X>{{}}.n();\n"), true),
        (format!("{have}int i = C<X>{{}}.s();\n"), true),
        ("struct Y {};\nint i = C<Y>{}.f();\n".to_owned(), false),
        ("struct Y {};\nint i = C<Y>{}.n();\n".to_owned(), false),
        ("struct Y {};\nint i = C<Y>{}.s();\n".to_owned(), false),
    ];
    same_by_every_route("array-object-qualifier", &template, &uses);
}

/// [basic.lookup.qual.general]/2, WP-6189. `s->N::B::m()` on an array whose
/// element class nothing has instantiated before the access: the
/// instantiation in the importer or behind the precompiled header instantiates
/// it and finds its `N`, as the textual one does.
#[test]
fn array_element_class_qualifier_survives_every_route() {
    let template = |export: &str| {
        format!(
            "{export}struct B1 {{ constexpr int m() const {{ return 1; }} }};\n\
             namespace N {{ using B = B1; }}\n\
             {export}template <class T> struct C {{\n\
             struct M : T {{}};\n\
             static const M s[2];\n\
             static constexpr int f() {{ int a = s->N::B::m(); int b = s->N::B::m();\n\
             return a * 10 + b; }}\n}};\n\
             {export}template <class T> struct O {{ struct M : T {{}}; static const M s[2]; }};\n\
             {export}template <class T> constexpr int g() {{ return O<T>::s->N::B::m(); }}\n"
        )
    };
    let has = "struct B2 { constexpr int m() const { return 2; } };\n\
        struct X : B1, B2 { struct N { using B = B2; }; };\n";
    let uses = [
        (format!("{has}static_assert(C<X>::f() == 22);\nstatic_assert(g<X>() == 2);\n"), true),
        // Without an `N` in the class the definition's stands.
        ("struct Y : B1 {};\nstatic_assert(C<Y>::f() == 11 && g<Y>() == 1);\n".to_owned(), true),
        (format!("{has}static_assert(C<X>::f() == 12);\n"), false),
    ];
    same_by_every_route("array-element-class-qualifier", &template, &uses);
}

/// Each program of `uses` (and whether it has to be accepted) gives the same
/// exit code and errors with `template("")` read textually, from a precompiled
/// header's snapshot, from module files of kind 1 and 2 and from the
/// declaration image (`template("export ")` in both), at levels 22 and 19. The
/// snapshot and the image must have been used.
fn same_by_every_route(name: &str, template: &dyn Fn(&str) -> String, uses: &[(String, bool)]) {
    let errors = |o: &Out| -> Vec<String> {
        let text = o.stderr.lines().filter_map(|l| l.split_once("error: "));
        text.map(|(_, e)| e.replace("@m", "")).collect()
    };
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let d = scratch(&format!("{name}-{}", &compat[15..]));
        std::fs::write(d.join("h.h"), template("")).unwrap();
        let module = format!("export module m;\n{}", template("export "));
        std::fs::write(d.join("m.cppm"), module).unwrap();
        ok(&d, &[compat, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let kinds: [(&str, &[&str]); 3] = [
            ("m1.pcm", &["-fkiln-bmi-kind=1"]),
            ("m2.pcm", &["-fkiln-bmi-kind=2", "-fno-kiln-bmi-image"]),
            ("mi.pcm", &["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
        ];
        for (file, flags) in kinds {
            let build = [&[compat][..], flags, &["--precompile", "m.cppm", "-o", file]].concat();
            ok(&d, &build);
        }
        for (program, accepted) in uses {
            std::fs::write(d.join("t.cpp"), format!("#include \"h.h\"\n{program}")).unwrap();
            std::fs::write(d.join("p.cpp"), program).unwrap();
            std::fs::write(d.join("u.cpp"), format!("import m;\n{program}")).unwrap();
            let read = |args: &[&str]| kiln(&d, &[&[compat, "-v", "-fsyntax-only"], args].concat());
            let textual = read(&["t.cpp"]);
            let code = i32::from(!accepted);
            assert_eq!(textual.code, code, "{compat}\n{program}{}", textual.stderr);
            let same = |route: &str, o: &Out, note: &str| {
                assert!(o.stderr.contains(note), "{route}: {}", o.stderr);
                assert_eq!(
                    (o.code, errors(o)),
                    (textual.code, errors(&textual)),
                    "{compat} {route}\n{program}"
                );
            };
            let pch = read(&["-include-pch", "h.pch", "p.cpp"]);
            same("snapshot", &pch, "matches; restoring it");
            for (route, image, file, note) in [
                ("kind 1", "-fno-kiln-bmi-image", "-fmodule-file=m=m1.pcm", ""),
                ("kind 2", "-fno-kiln-bmi-image", "-fmodule-file=m=m2.pcm", ""),
                (
                    "image",
                    "-fkiln-bmi-image",
                    "-fmodule-file=m=mi.pcm",
                    "imported 'm' from its declaration image",
                ),
            ] {
                same(route, &read(&[image, file, "u.cpp"]), note);
            }
        }
    }
}

/// A damaged kind-2 file is a diagnostic, never a crash: truncations and
/// flips (caught by the checksum), and a damaged carried-constants
/// section behind a valid checksum (caught by its own reader).
#[test]
fn kind2_damaged_files_are_diagnosed() {
    use kiln_pp::bmi;
    let d = setup_cm("kind2-damaged");
    ok(&d, &["--precompile", "cm.cppm", "-o", "cm.pcm"]);
    let good = std::fs::read(d.join("cm.pcm")).unwrap();
    let n = good.len();
    let mut cases: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..8 {
        let cut = n - 1 - i * 7;
        cases.push((format!("truncated to {cut}"), good[..cut].to_vec()));
        let mut b = good.clone();
        b[cut] ^= 0x5a;
        cases.push((format!("byte {cut} flipped"), b));
    }
    let capsule = bmi::read(&good).unwrap();
    let sec = capsule.section(bmi::SECTION_CONSTS).unwrap().to_vec();
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    for i in 0..24 {
        let mut c = capsule.clone();
        let s = c.sections.iter_mut().find(|s| s.tag == bmi::SECTION_CONSTS).unwrap();
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        match i % 3 {
            0 => s.bytes.truncate((seed % sec.len() as u64) as usize),
            1 => s.bytes[(seed % sec.len() as u64) as usize] ^= 0xff,
            _ => s.bytes.push(0),
        }
        cases.push((format!("section damage {i}"), bmi::write(&c)));
    }
    for (what, bytes) in cases {
        std::fs::write(d.join("bad.pcm"), &bytes).unwrap();
        let o = kiln(&d, &["-fsyntax-only", "-fmodule-file=cm=bad.pcm", "u.cpp"]);
        // A flipped value byte may still decode to a well-formed entry
        // (then checked against its type, or simply a different constant
        // the static_asserts reject); never a panic.
        assert!(o.code == 0 || o.code == 1, "{what}: {}", o.stderr);
        if what.starts_with("truncated") || what.starts_with("byte") {
            assert!(o.stderr.contains("fatal error: "), "{what}: {}", o.stderr);
        }
    }
}

// --- WP-1046: results inside instantiations (§11.11 Part 2) -----------

const CT: &str = include_str!("../../../tests/conformance/module.interface/Inputs/ct.cppm");
const CT_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/carried-instantiations-run.cpp");
const CT_ERR: &str =
    include_str!("../../../tests/conformance/module.interface/carried-instantiations-errors.cpp");

/// Kind 2 carries the results of evaluations inside the module's own
/// template instantiations (static data members, `static_assert`s, local
/// constexpr variables, `if constexpr`, array bounds, non-type
/// arguments, and a body instantiated at the unit's end): a kind-2
/// importer re-runs none of the expensive ones, and its diagnostics and
/// IR are those of kind 1.
#[test]
fn kind2_carries_instantiation_results() {
    let d = scratch("kind2-inst");
    std::fs::write(d.join("ct.cppm"), CT).unwrap();
    std::fs::write(d.join("run.cpp"), CT_RUN).unwrap();
    std::fs::write(d.join("err.cpp"), CT_ERR).unwrap();
    let o = kiln(&d, &["-v", "--precompile", "ct.cppm", "-o", "ct2.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains(" inside template instantiations"), "{}", o.stderr);
    ok(&d, &["-fkiln-bmi-kind=1", "--precompile", "ct.cppm", "-o", "ct1.pcm"]);
    ok(&d, &["--precompile", "ct.cppm", "-o", "ct2b.pcm"]);
    let two = std::fs::read(d.join("ct2.pcm")).unwrap();
    assert_eq!(two, std::fs::read(d.join("ct2b.pcm")).unwrap(), "kind 2 is deterministic");

    let mut seen = Vec::new();
    for k in ["1", "2"] {
        // The same file name for both kinds, so the outputs compare.
        std::fs::copy(d.join(format!("ct{k}.pcm")), d.join("ct.pcm")).unwrap();
        let r = format!("r{k}.json");
        let rep = format!("-fconstexpr-report={r}");
        ok(&d, &["-fsyntax-only", "-fmodule-file=ct=ct.pcm", &rep, "run.cpp"]);
        let lines = report(&d.join(&r));
        let module: Vec<_> = lines.iter().filter(|(l, _)| l.starts_with("ct.cppm:")).collect();
        let steps: u64 = module.iter().map(|(_, s)| s).sum();
        if k == "1" {
            assert!(module.len() >= 15 && steps > 20_000, "kind 1 re-evaluates: {lines:?}");
        } else {
            // Left: the importer's own instantiations (`Fib<5>`, `big`
            // of `Fib<19>`/`Fib<20>`, `Fib<10>`), a few steps each.
            assert!(steps < 1_000, "kind 2 re-evaluated: {lines:?}");
            // Neither `twice`'s local constexpr variable nor that of
            // `runtime_twice`, which the importer instantiates at its own
            // end of TU, after the replay.
            assert!(
                !module
                    .iter()
                    .any(|(l, _)| l.starts_with("ct.cppm:13:") || l.starts_with("ct.cppm:35:")),
                "a local constexpr variable re-evaluated: {lines:?}"
            );
        }
        let e = kiln(&d, &["-fsyntax-only", "-fmodule-file=ct=ct.pcm", "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        ok(&d, &["-S", "-emit-llvm", "-fmodule-file=ct=ct.pcm", "run.cpp", "-o", "run.ll"]);
        let ir = std::fs::read_to_string(d.join("run.ll")).unwrap();
        seen.push((e.stderr, ir));
    }
    assert!(seen[0].0.contains("'6765 == 6764'"), "{}", seen[0].0);
    assert_eq!(seen[0].0, seen[1].0, "diagnostics differ between kinds");
    assert!(seen[0].1 == seen[1].1, "IR differs between kinds");

    // A damaged section with instantiation keys behind a valid checksum
    // is a diagnostic or a fallback, never a crash.
    let capsule = kiln_pp::bmi::read(&two).unwrap();
    let len = capsule.section(kiln_pp::bmi::SECTION_CONSTS).unwrap().len() as u64;
    let mut rng = 0x9e37_79b9_7f4a_7c15u64;
    for i in 0..24 {
        let mut c = capsule.clone();
        let s = c.sections.iter_mut().find(|s| s.tag == kiln_pp::bmi::SECTION_CONSTS).unwrap();
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        match i % 2 {
            0 => s.bytes.truncate((rng % len) as usize),
            _ => s.bytes[(rng % len) as usize] ^= 0xff,
        }
        std::fs::write(d.join("bad.pcm"), kiln_pp::bmi::write(&c)).unwrap();
        let o = kiln(&d, &["-fsyntax-only", "-fmodule-file=ct=bad.pcm", "run.cpp"]);
        assert!(o.code == 0 || o.code == 1, "damage {i}: {}", o.stderr);
    }
}

const CV: &str = include_str!("../../../tests/conformance/module.interface/Inputs/cv.cppm");
const CV_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/carried-pointers-run.cpp");
const CR: &str = include_str!("../../../tests/conformance/module.interface/Inputs/cr.cppm");
const CR_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/carried-reflections-run.cpp");
const CL: &str = include_str!("../../../tests/conformance/module.interface/Inputs/cl.cppm");
const CL_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/carried-literals-run.cpp");
const CX: &str = include_str!("../../../tests/conformance/module.interface/Inputs/cx.cppm");
const CX_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/carried-reflections-more-run.cpp");

/// WP-1047: kind 2 carries pointer, reference, member-pointer and
/// reflection values and the results inside specializations keyed on
/// them (`X<&g>`, `HW<h>`, `Wrap<^^S>`): a kind-2 importer re-evaluates
/// none of the module's initializers, and its IR (the specializations'
/// mangled names and addresses) is that of kind 1. WP-1160: so do
/// pointers to string literals, temporaries and labels (`cl`) and
/// reflections of alias template specializations, data member
/// specifications and annotations (`cx`); `-v` names the first value not
/// carried also when others are, and a damaged section of them is a
/// fallback or a diagnostic, never a crash.
#[test]
fn kind2_carries_pointer_and_reflection_values() {
    let d = scratch("kind2-values");
    let support = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/support");
    for (m, src, run, extra) in [
        ("cv", CV, CV_RUN, false),
        ("cr", CR, CR_RUN, true),
        ("cl", CL, CL_RUN, false),
        ("cx", CX, CX_RUN, true),
    ] {
        std::fs::write(d.join(format!("{m}.cppm")), src).unwrap();
        std::fs::write(d.join(format!("{m}-run.cpp")), run).unwrap();
        let mut base = vec!["-std=c++26"];
        if extra {
            base.extend(["-freflection", "-I", support]);
        }
        let args = |more: &[&str]| -> Vec<String> {
            base.iter().chain(more).map(|s| (*s).to_owned()).collect()
        };
        let kiln =
            |d: &Path, a: Vec<String>| kiln(d, &a.iter().map(String::as_str).collect::<Vec<_>>());
        let ok = |d: &Path, a: Vec<String>| {
            let o = kiln(d, a);
            assert_eq!(o.code, 0, "{}", o.stderr);
        };
        let cppm = format!("{m}.cppm");
        let o = kiln(&d, args(&["-v", "--precompile", &cppm, "-o", &format!("{m}2.pcm")]));
        assert_eq!(o.code, 0, "{}", o.stderr);
        if m != "cl" {
            assert!(o.stderr.contains(" inside template instantiations"), "{}", o.stderr);
        }
        // `cv` and `cl` carry every result; the trial evaluations of
        // `bases_of(...)` and `annotations_of(...)` in `cr` and `cx` fail,
        // and `-v` says so beside the count.
        let why = match m {
            "cv" | "cl" => None,
            "cx" => Some(
                "constant results, 2 inside template instantiations (first not carried: an evaluation that failed)",
            ),
            _ => Some(" (first not carried: "),
        };
        match why {
            Some(w) => assert!(o.stderr.contains(w), "{}", o.stderr),
            None => assert!(!o.stderr.contains("first not carried"), "{}", o.stderr),
        }
        ok(&d, args(&["-fkiln-bmi-kind=1", "--precompile", &cppm, "-o", &format!("{m}1.pcm")]));
        // A trial evaluation of `bases_of(...)` / `parameters_of(...)` on
        // its own fails (its vector is not a constant) and is not carried.
        let failed: Vec<String> = src
            .lines()
            .enumerate()
            .filter(|(_, l)| l.contains("_of(^^"))
            .map(|(i, _)| format!("{m}.cppm:{}:", i + 1))
            .collect();
        let mut irs = Vec::new();
        for k in ["1", "2"] {
            std::fs::copy(d.join(format!("{m}{k}.pcm")), d.join(format!("{m}.pcm"))).unwrap();
            let file = format!("-fmodule-file={m}={m}.pcm");
            let rep = format!("-fconstexpr-report={m}{k}.json");
            let run = format!("{m}-run.cpp");
            ok(&d, args(&["-fsyntax-only", &file, &rep, &run]));
            let lines = report(&d.join(format!("{m}{k}.json")));
            let module: Vec<_> = lines
                .iter()
                .filter(|(l, _)| l.starts_with(&format!("{m}.cppm:")))
                .filter(|(l, _)| !failed.iter().any(|f| l.starts_with(f.as_str())))
                .collect();
            if k == "1" {
                assert!(module.len() >= 13, "kind 1 re-evaluates: {lines:?}");
            } else {
                assert!(module.is_empty(), "kind 2 re-evaluated: {module:?}");
            }
            let ll = format!("{m}{k}.ll");
            ok(&d, args(&["-S", "-emit-llvm", &file, &run, "-o", &ll]));
            irs.push(std::fs::read_to_string(d.join(&ll)).unwrap());
        }
        assert!(irs[0] == irs[1], "{m}: IR differs between kinds");
        if m == "cl" || m == "cx" {
            damage_consts(
                &d,
                &format!("{m}2.pcm"),
                &args(&[
                    "-fsyntax-only",
                    &format!("-fmodule-file={m}=bad.pcm"),
                    &format!("{m}-run.cpp"),
                ]),
            );
        }
    }
}

/// Damages the carried-constants section of `pcm` (behind a valid
/// checksum) and compiles `args` against each damaged copy as `bad.pcm`:
/// a diagnostic or a fallback, never a crash.
fn damage_consts(d: &Path, pcm: &str, args: &[String]) {
    let capsule = kiln_pp::bmi::read(&std::fs::read(d.join(pcm)).unwrap()).unwrap();
    let len = capsule.section(kiln_pp::bmi::SECTION_CONSTS).unwrap().len() as u64;
    let mut rng = 0x2545_f491_4f6c_dd1du64;
    for i in 0..16 {
        let mut c = capsule.clone();
        let s = c.sections.iter_mut().find(|s| s.tag == kiln_pp::bmi::SECTION_CONSTS).unwrap();
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        match i % 2 {
            0 => s.bytes.truncate((rng % len) as usize),
            _ => s.bytes[(rng % len) as usize] ^= 0xff,
        }
        std::fs::write(d.join("bad.pcm"), kiln_pp::bmi::write(&c)).unwrap();
        let o = kiln(d, &args.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(o.code == 0 || o.code == 1, "{pcm} damage {i}: {}", o.stderr);
    }
}

/// An interface the declaration image carries entirely (spec/modules.md
/// §11.11 "Part 2a").
const IM: &str = "export module im;\n\
                  namespace ns {\n\
                  export int add(int a, int b);\n\
                  int add(int a, int b) { return a + b; }\n\
                  export enum class E : short { a, b = 7 };\n\
                  export using P = const int *;\n\
                  }\n\
                  export long twice(long x) { return 2 * x; }\n";
const IUSE: &str = "import im;\n\
                    static_assert(static_cast<int>(ns::E::b) == 7);\n\
                    int main() { ns::P p = nullptr; return ns::add(1, 2) + twice(2) == 7 && !p ? 0 : 1; }\n";

fn setup_im(name: &str) -> scratch::ScratchDir {
    let d = scratch(name);
    std::fs::write(d.join("im.cppm"), IM).unwrap();
    std::fs::write(d.join("u.cpp"), IUSE).unwrap();
    d
}

/// `-fkiln-bmi-image` writes the declaration image (deterministically,
/// with a `-v` note), an importer with the flag builds the unit from it
/// without parsing the unit's source (a capsule whose source is blanked
/// still imports), and one without the flag ignores it.
#[test]
fn kind2_declaration_image() {
    use kiln_pp::bmi;
    let d = setup_im("image");
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "im.cppm", "-o", "im.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of 12 declarations"), "{}", o.stderr);
    ok(&d, &["-fkiln-bmi-image", "--precompile", "im.cppm", "-o", "im2.pcm"]);
    let good = std::fs::read(d.join("im.pcm")).unwrap();
    assert_eq!(good, std::fs::read(d.join("im2.pcm")).unwrap(), "the image is deterministic");
    assert!(bmi::read(&good).unwrap().section(bmi::SECTION_IMAGE).is_some());
    ok(&d, &["--precompile", "im.cppm", "-o", "plain.pcm"]);
    let plain = bmi::read(&std::fs::read(d.join("plain.pcm")).unwrap()).unwrap();
    assert!(plain.section(bmi::SECTION_IMAGE).is_none(), "the image is off by default");

    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        ok(&d, &[flag, "-fsyntax-only", "-fmodule-file=im=im.pcm", "u.cpp"]);
        ok(&d, &["-c", "im.pcm", "-o", "im.o"]);
        ok(&d, &[flag, "-fmodule-file=im=im.pcm", "u.cpp", "im.o", "-o", "u"]);
        assert!(Command::new(d.join("u")).status().unwrap().success(), "{flag} program");
    }

    // Blank the unit's source in the capsule (same length): only an
    // importer that does not replay it still compiles.
    let mut c = bmi::read(&good).unwrap();
    let text = &mut c.files[0].text;
    *text = text.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
    std::fs::write(d.join("blank.pcm"), bmi::write(&c)).unwrap();
    ok(&d, &["-fkiln-bmi-image", "-fsyntax-only", "-fmodule-file=im=blank.pcm", "u.cpp"]);
    let o = kiln(&d, &["-fsyntax-only", "-fmodule-file=im=blank.pcm", "u.cpp"]);
    assert_eq!(o.code, 1, "replaying a blank source fails: {}", o.stderr);
}

/// Classes declared and named in arrays by a unit whose declaration image
/// the importer loads, and defined by the importer: the same layouts and
/// members as in one text (WP-5906; the evaluator's index of waiting type
/// entries is not stored).
#[test]
fn image_classes_completed_by_importer() {
    use kiln_pp::bmi;
    let d = scratch("image-completed-by-importer");
    let unit = r#"extern "C++" { struct S; struct Outer; }
constexpr S (*s2)[2] = nullptr;
constexpr S (*s23)[2][3] = nullptr;
constexpr Outer (*outers)[2] = nullptr;
constexpr bool none = !s2 && !s23 && !outers;
extern "C++" { struct Early { Early (*kids)[2]; mutable int hits; int k; }; }
constexpr Early early{nullptr, 0, 1};
"#;
    let user = r"
static_assert(none && !s2 && !s23 && early.k == 1);
constexpr S (*s5)[5] = nullptr;
static_assert(!s5);
struct alignas(16) S { S (*self)[2]; long a; mutable int m; };
struct Inner { Outer (*up)[2]; mutable int hits; int k; };
struct Outer { Inner in[2]; long l; };
static_assert(sizeof(S[2]) == 64 && sizeof(S[2][3]) == 192 && sizeof(S[5]) == 160);
constexpr S sv[2][3] = {{{nullptr, 1, 2}, {nullptr, 3, 4}}, {{nullptr, 5, 6}, {nullptr, 7, 8}}};
static_assert(sv[1][1].a == 7 && s23 == nullptr);
constexpr Outer ov[2] = {{{{nullptr, 0, 3}, {nullptr, 0, 4}}, 5}, {{{nullptr, 0, 6}, {nullptr, 0, 7}}, 8}};
static_assert(ov[1].in[1].k == 7 && sizeof(Outer[2]) == 80 && outers == nullptr);
constexpr Early ev[2] = {{nullptr, 0, 2}, {nullptr, 0, 3}};
";
    let exported = unit
        .replace("{ struct", "{ export struct")
        .replace("; struct Outer", "; export struct Outer")
        .replace("\nconstexpr", "\nexport constexpr");
    std::fs::write(d.join("w.cppm"), format!("export module w;\n{exported}")).unwrap();
    for (name, head) in [("u", "import w;\n"), ("text", unit)] {
        std::fs::write(d.join(format!("{name}.cpp")), format!("{head}{user}")).unwrap();
        for member in ["sv[1][1].m", "ov[1].in[1].hits", "ev[1].hits"] {
            let bad = format!("{head}{user}constexpr int no = {member};\n");
            std::fs::write(d.join(format!("{name}-{}.cpp", &member[..2])), bad).unwrap();
        }
    }
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        ok(&d, &[level, "-fkiln-bmi-image", "--precompile", "w.cppm", "-o", "w.pcm"]);
        // From the image alone: with the unit's source blanked.
        let mut c = bmi::read(&std::fs::read(d.join("w.pcm")).unwrap()).unwrap();
        assert!(c.section(bmi::SECTION_IMAGE).is_some(), "{level}");
        let text = &mut c.files[0].text;
        *text = text.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
        std::fs::write(d.join("w.pcm"), bmi::write(&c)).unwrap();
        let base = [level, "-fkiln-bmi-image", "-fsyntax-only", "-fmodule-file=w=w.pcm"];
        for name in ["u", "text"] {
            ok(&d, &[&base[..], &[&format!("{name}.cpp")]].concat());
            for v in ["sv", "ov", "ev"] {
                let o = kiln(&d, &[&base[..], &[&format!("{name}-{v}.cpp")]].concat());
                assert_eq!(o.code, 1, "{level} {name} {v}");
                assert!(o.stderr.contains("read of mutable member"), "{name} {v}: {}", o.stderr);
            }
        }
    }
}

/// The evaluator's array types over a class completed later, in the
/// module or (declared in its global module fragment) by the importer, have
/// the complete class's size and alignment, whether the importer replays the
/// unit, takes its constants or builds it from the image alone (WP-5906).
#[test]
fn array_of_class_completed_later_in_every_kind() {
    use kiln_pp::bmi;
    let d = scratch("array-completed-later");
    let unit = r"export module al;
export struct S;
constexpr S (*early)[2][3] = nullptr;
static_assert(early == nullptr);
export struct S { long a, b; };
export constexpr S rows[2][3] = {{{1, 2}, {3, 4}, {5, 6}}, {{7, 8}, {9, 10}, {11, 12}}};
export constexpr unsigned long size = sizeof(S[3]);
export constexpr int second(const S (*p)[3]) { return p[1][2].b; }
export enum E { A, B = ((E(*)[3])0 == nullptr), C = 1LL << 40 };
export constexpr E big = C;
export constexpr unsigned long unbounded = alignof(S[][3]), unbounded_int = alignof(int[]);
template <class T> struct Pair { T a, b; };
export struct Cell { _Atomic(Pair<int>) v; char z; };
export constexpr unsigned long cell = sizeof(Cell);
export template <class T> struct Slot { _Atomic(Pair<T>) v; char z; };
";
    let user = r"import al;
static_assert(size == 48 && sizeof(S[3]) == 48 && second(rows) == 12);
static_assert(big == C && sizeof(E[3]) == 24);
static_assert(unbounded == 8 && unbounded_int == 4);
static_assert(cell == 16 && sizeof(Cell) == 16 && sizeof(Slot<short>) == 8);
int array[size == sizeof(rows[0]) ? 1 : -1];
";
    // A unit with a global module fragment has no declaration image.
    let global = format!(
        "module;\nstruct G;\n{unit}export using GA = G[3];\nexport constexpr GA *none = nullptr;\n\
         export constexpr bool is_none = none == nullptr;\n"
    );
    let global_user = format!(
        "struct G;\n{user}static_assert(is_none && none == nullptr);\nstruct G {{ double x, y; }};\n\
         static_assert(sizeof(GA) == 48 && alignof(GA) == 8 && alignof(G[]) == 8);\n"
    );
    for (name, text) in
        [("al.cppm", unit), ("u.cpp", user), ("g.cppm", &global), ("gu.cpp", &global_user)]
    {
        std::fs::write(d.join(name), text).unwrap();
    }
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2", "-fkiln-bmi-image"] {
            for (unit, user) in [("al.cppm", "u.cpp"), ("g.cppm", "gu.cpp")] {
                ok(&d, &[level, kind, "--precompile", unit, "-o", "al.pcm"]);
                ok(&d, &[level, kind, "-fsyntax-only", "-fmodule-file=al=al.pcm", user]);
            }
        }
        // From the image alone: with the unit's source blanked.
        ok(&d, &[level, "-fkiln-bmi-image", "--precompile", "al.cppm", "-o", "al.pcm"]);
        let mut c = bmi::read(&std::fs::read(d.join("al.pcm")).unwrap()).unwrap();
        assert!(c.section(bmi::SECTION_IMAGE).is_some(), "{level}");
        let text = &mut c.files[0].text;
        *text = text.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
        std::fs::write(d.join("al.pcm"), bmi::write(&c)).unwrap();
        ok(&d, &[level, "-fkiln-bmi-image", "-fsyntax-only", "-fmodule-file=al=al.pcm", "u.cpp"]);
    }
}

/// The value of an `alignof` and `alignas` operand written in the unit, before
/// the importer defines the opaque enumeration it names, and the active
/// members of the unions of an exported array ([expr.alignof],
/// [class.union.general]/2, WP-5906): in a program linked from a module file
/// of each kind, and from the declaration image alone.
#[test]
fn alignof_before_definition_and_arrays_of_unions_in_every_kind() {
    use kiln_pp::bmi;
    let d = scratch("alignof-before-definition");
    std::fs::write(
        d.join("al.cppm"),
        r#"export module al;
extern "C++" { export enum E : char; }
export int plain() { return alignof(E); }
export inline int in_inline() { return alignof(E[2]); }
export inline int of_expression(E &e) { return __alignof__(e); }
export template <class T> int in_template() { return alignof(E) + sizeof(T); }
export template <class T> int of_parameter() { return alignof(T); }
export struct Aligned { char a; alignas(E) char b; };
export union U { int i; char c; };
export constexpr U letter(char c) { U u{0}; u.c = c; return u; }
export constexpr U table[3] = {{1}, letter('b'), {3}};
export constexpr U grid[2][2] = {{{1}, letter('c')}, {letter('d'), {4}}};
export constexpr int read(const U (&t)[3]) { auto [p, q, r] = t; return p.i + (q.c == 'b') + r.i; }
export constexpr U (*huge)[1L << 40] = nullptr;
"#,
    )
    .unwrap();
    std::fs::write(
        d.join("u.cpp"),
        r"import al;
enum __attribute__((aligned(8))) E : char { X };
static_assert(table[1].c == 'b' && table[2].i == 3 && grid[1][0].c == 'd' && read(table) == 5);
constexpr int copied() { auto [a, b] = grid; return a[0].i + (a[1].c == 'c') + (b[0].c == 'd') + b[1].i; }
static_assert(copied() == 7 && !huge);
int main() {
  E e = X;
  return plain() == 1 && in_inline() == 1 && of_expression(e) == 1 && in_template<char>() == 2 &&
         of_parameter<E>() == 8 && sizeof(Aligned) == 2 && alignof(E) == 8 ? 0 : 1;
}
",
    )
    .unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (kind, blank) in [
            ("-fkiln-bmi-kind=1", false),
            ("-fkiln-bmi-kind=2", false),
            ("-fkiln-bmi-image", false),
            ("-fkiln-bmi-image", true),
        ] {
            ok(&d, &[level, kind, "--precompile", "al.cppm", "-o", "al.pcm"]);
            ok(&d, &[level, "-c", "al.pcm", "-o", "al.o"]);
            if blank {
                let mut c = bmi::read(&std::fs::read(d.join("al.pcm")).unwrap()).unwrap();
                assert!(c.section(bmi::SECTION_IMAGE).is_some(), "{level}");
                let text = &mut c.files[0].text;
                *text = text.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
                std::fs::write(d.join("al.pcm"), bmi::write(&c)).unwrap();
            }
            ok(&d, &[level, kind, "-fmodule-file=al=al.pcm", "u.cpp", "al.o", "-o", "u"]);
            let status = Command::new(d.join("u")).status().unwrap();
            assert!(status.success(), "{level} {kind} blank: {blank}");
        }
    }
}

/// [EXT] An array of an enumeration that gets its `aligned` attribute later
/// keeps its size (WP-6345): `offsetof`, a template argument made from it, the
/// difference of two pointers, a variable array of arrays and the class layout
/// agree from the text, a PCH, each kind of module file and the image alone.
#[test]
fn array_of_an_enumeration_aligned_later_in_every_kind() {
    use kiln_pp::bmi;
    let d = scratch("array-of-enumeration-aligned-later");
    let decls = r"X enum E : char;
X typedef E A[3];
X struct M { A m[4]; };
X enum __attribute__((aligned(8))) E : char { V };
X template <int N> struct Value { static constexpr int value = N; };
X typedef char Bound[__builtin_offsetof(M, m[2])];
X enum Enumerator { enumerator = __builtin_offsetof(M, m[2]) };
X struct Holder { char c[__builtin_offsetof(M, m[2])]; };
X constexpr bool unique = __has_unique_object_representations(M);
X inline int emitted(M &m) { return (char *)&m.m[1] - (char *)&m; }
X inline int apart(A *p, int n) { A *q = p + n; return q - p; }
";
    // An image has no form for a `__builtin_offsetof` expression: of the
    // declarations above it holds the value 6, and with these there is none.
    let constants = r"X constexpr int constant = __builtin_offsetof(M, m[1]);
X using Named = Value<__builtin_offsetof(M, m[2])>;
";
    let use_constants = "static_assert(constant == 3 && Named::value == 6);\n";
    let user = r"static_assert(sizeof(Bound) == 6 && enumerator == 6 && sizeof(Holder) == 6);
static_assert(unique && Value<__builtin_offsetof(M, m[2])>::value == 6);
static_assert(sizeof(A) == 3 && sizeof(M) == 32 && __builtin_offsetof(M, m[1]) == 3);
M m;
int main() { return emitted(m) == 3 && apart(m.m, 2) == 2 ? 0 : 1; }
";
    let text = format!("{decls}{constants}").replace("X ", "");
    std::fs::write(d.join("al.h"), &text).unwrap();
    std::fs::write(d.join("t.cpp"), format!("{text}{use_constants}{user}")).unwrap();
    std::fs::write(d.join("p.cpp"), format!("{use_constants}{user}")).unwrap();
    let run = |what: &str| {
        let status = Command::new(d.join("u")).status().unwrap();
        assert!(status.success(), "{what}");
    };
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        ok(&d, &[level, "t.cpp", "-o", "u"]);
        run(&format!("{level} text"));
        ok(&d, &[level, "-x", "c++-header", "al.h", "-o", "al.pch"]);
        ok(&d, &[level, "-include-pch", "al.pch", "p.cpp", "-o", "u"]);
        run(&format!("{level} PCH"));
        for (kind, blank) in [
            ("-fkiln-bmi-kind=1", false),
            ("-fkiln-bmi-kind=2", false),
            ("-fkiln-bmi-image", false),
            ("-fkiln-bmi-image", true),
        ] {
            let image = kind == "-fkiln-bmi-image";
            let (more, use_more) = if image { ("", "") } else { (constants, use_constants) };
            let unit = format!("export module al;\n{decls}{more}").replace("X ", "export ");
            std::fs::write(d.join("al.cppm"), unit).unwrap();
            std::fs::write(d.join("u.cpp"), format!("import al;\n{use_more}{user}")).unwrap();
            ok(&d, &[level, kind, "--precompile", "al.cppm", "-o", "al.pcm"]);
            ok(&d, &[level, "-c", "al.pcm", "-o", "al.o"]);
            if image {
                let c = bmi::read(&std::fs::read(d.join("al.pcm")).unwrap()).unwrap();
                assert!(c.section(bmi::SECTION_IMAGE).is_some(), "{level}");
            }
            if blank {
                blank_source(&d, "al.pcm", "al.pcm");
            }
            ok(&d, &[level, kind, "-fmodule-file=al=al.pcm", "u.cpp", "al.o", "-o", "u"]);
            run(&format!("{level} {kind} blank: {blank}"));
        }
    }
}

/// A unit that reverts a trait keyword (`struct __is_void`, spec/parse.md
/// §1 "Trait keywords") writes no declaration image, so its importers
/// replay it and see the name as an identifier, as clang 22's do
/// (WP-1721).
#[test]
fn kind2_declaration_image_reverted_trait() {
    let d = scratch("image-reverted-trait");
    std::fs::write(d.join("rt.cppm"), "export module rt;\nexport struct __is_void { int x; };\n")
        .unwrap();
    std::fs::write(
        d.join("u.cpp"),
        "import rt;\nint first;\n__is_void v{1};\nstatic_assert(__is_void(void));\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "rt.cppm", "-o", "rt.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stderr.contains("(no declaration image: a trait keyword reverted to an identifier)"),
        "{}",
        o.stderr
    );
    // Replayed: no image, so no note.
    let notes = image_notes(&d, &["-fsyntax-only", "-fmodule-file=rt=rt.pcm", "u.cpp"]);
    assert!(notes.is_empty(), "{notes:?}");
}

/// Stage S2 (§11.11 "Part 2a", WP-1064): inline, constexpr and consteval
/// bodies and variable initializers come from the image alone. With the
/// unit's source blanked in the capsule, an importer still evaluates
/// and calls them.
#[test]
fn kind2_declaration_image_bodies() {
    use kiln_pp::bmi;
    let d = scratch("image-bodies");
    let src = "export module b;\n\
               export constexpr int fact(int n) { int r = 1; for (int i = 2; i <= n; ++i) r *= i; return r; }\n\
               export consteval int sq(int x) { return x * x; }\n\
               export inline int pick(int x, int d = 4) { switch (x) { case 0: return d; default: return x; } }\n\
               export constexpr int kFact = fact(4);\n\
               export const int kBound = 3;\n\
               export inline int counter = sq(2);\n";
    std::fs::write(d.join("b.cppm"), src).unwrap();
    std::fs::write(
        d.join("u.cpp"),
        "int r = 0, i = 0; // names of `fact`'s locals: not gated\n\
         import b;\n\
         static_assert(fact(5) == 120 && sq(3) == 9 && kFact == 24 && kBound == 3);\n\
         int arr[kBound];\n\
         int main() { return pick(0) + pick(2) + counter + fact(3) - (int)sizeof(arr) / (int)sizeof(int) == 13 ? 0 : 1; }\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "b.cppm", "-o", "b.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    let good = std::fs::read(d.join("b.pcm")).unwrap();
    ok(&d, &["-c", "b.pcm", "-o", "b.o"]);
    let mut c = bmi::read(&good).unwrap();
    let text = &mut c.files[0].text;
    *text = text.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
    std::fs::write(d.join("blank.pcm"), bmi::write(&c)).unwrap();
    ok(&d, &["-fkiln-bmi-image", "-fmodule-file=b=blank.pcm", "u.cpp", "b.o", "-o", "u"]);
    assert!(Command::new(d.join("u")).status().unwrap().success(), "program from the image");
}

/// `pcm` with its unit's source blanked (same length): only an importer
/// that builds the unit from its declaration image still compiles.
fn blank_source(d: &Path, pcm: &str, out: &str) {
    use kiln_pp::bmi;
    let mut c = bmi::read(&std::fs::read(d.join(pcm)).unwrap()).unwrap();
    let text = &mut c.files[0].text;
    *text = text.bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
    std::fs::write(d.join(out), bmi::write(&c)).unwrap();
}

/// [`blank_source`] for a unit whose image has a preamble (S6): keeps
/// the preamble, which the importer replays, and blanks the rest.
fn blank_after_preamble(d: &Path, pcm: &str, out: &str) {
    use kiln_pp::bmi;
    let mut c = bmi::read(&std::fs::read(d.join(pcm)).unwrap()).unwrap();
    let img = c.sections.iter().find(|s| s.tag == bmi::SECTION_IMAGE).expect("an image");
    let p = bmi::image_header(&img.bytes).unwrap().preamble.expect("a preamble") as usize;
    let text = &mut c.files[0].text;
    let rest: String = text[p..].bytes().map(|b| if b == b'\n' { '\n' } else { ' ' }).collect();
    text.truncate(p);
    text.push_str(&rest);
    std::fs::write(d.join(out), bmi::write(&c)).unwrap();
}

/// The import notes of an image-enabled `-v` compile of `args`, which
/// succeeds.
fn image_notes(d: &Path, args: &[&str]) -> Vec<String> {
    let o = kiln(d, &[&["-v", "-fkiln-bmi-image"], args].concat());
    assert_eq!(o.code, 0, "{args:?}: {}", o.stderr);
    o.stderr
        .lines()
        .filter(|l| l.starts_with("note: imported '") || l.starts_with("note: replayed '"))
        .map(str::to_owned)
        .collect()
}

const IMGT: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-template.cppm");
const IMGT_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-template-run.cpp");

/// Stage S4 (§11.11 "Templates as patterns", WP-1066): function templates
/// come from the image as patterns. With the unit's source blanked, an
/// importer still instantiates them (deduced and explicit, type and
/// non-type arguments), its IR is the replay's, the interface's own
/// instantiation keeps its carried constant, and an ill-formed
/// instantiation is diagnosed exactly as after a replay.
#[test]
fn kind2_declaration_image_templates() {
    let d = scratch("image-templates");
    std::fs::write(d.join("t.cppm"), IMGT).unwrap();
    std::fs::write(d.join("u.cpp"), IMGT_RUN).unwrap();
    std::fs::write(
        d.join("err.cpp"),
        "import imgt;\nstruct S {};\nint main() { S s; it::add(s, s); return it::scale<int, 2>(s); }\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "t.cppm", "-o", "t.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of 44 declarations"), "{}", o.stderr);
    ok(&d, &["-c", "t.pcm", "-o", "t.o"]);
    blank_source(&d, "t.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgt=blank.pcm", "u.cpp", "t.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imgt' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "5 3.5 12 10 25 42 7 8 2 9 15 6766 6765 | 4 1\n"
    );

    // The same IR from the image (blank source) as from the replay.
    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "t.pcm")] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        let m = "-fmodule-file=imgt=m.pcm";
        ok(&d, &[flag, m, "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
        // `heavy<int>`'s `k` is the interface's carried constant: the
        // importer evaluates nothing of the module's.
        ok(&d, &[flag, m, "-fsyntax-only", "-fconstexpr-report=r.json", "u.cpp"]);
        let fib: u64 = report(&d.join("r.json"))
            .iter()
            .filter(|(l, _)| l.starts_with("t.cppm:"))
            .map(|(_, s)| s)
            .sum();
        assert!(fib < 1_000, "{flag}: re-evaluated fib(20): {fib} steps");
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    // Instantiation diagnostics, with the real source: identical.
    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-fsyntax-only", "-fmodule-file=imgt=t.pcm", "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    assert!(
        errs[0].contains("in instantiation of function template specialization"),
        "{}",
        errs[0]
    );
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
}

const IMGPK: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-pack.cppm");
const IMGPK_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-pack-run.cpp");

/// WP-1279 (§11.11 "Templates as patterns"): template parameter packs,
/// function parameter packs, `sizeof...`, fold-expressions, `auto` in
/// patterns and non-type default template arguments come from the image.
/// With the unit's source blanked, an importer still instantiates them,
/// its IR is the replay's, and an ill-formed instantiation (an error at a
/// fold's operator, a rejected default) is diagnosed exactly as after a
/// replay.
#[test]
fn kind2_declaration_image_packs() {
    let d = scratch("image-packs");
    std::fs::write(d.join("p.cppm"), IMGPK).unwrap();
    std::fs::write(d.join("u.cpp"), IMGPK_RUN).unwrap();
    std::fs::write(
        d.join("err.cpp"),
        "import imgp;\nstruct S {};\n\
         int main() { S s; ip::sum(s, s); return ip::sz<S, 1, 2>() + ip::def<s>() + ip::all(s); }\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "p.cppm", "-o", "p.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    ok(&d, &["-c", "p.pcm", "-o", "p.o"]);
    blank_source(&d, "p.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgp=blank.pcm", "u.cpp", "p.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imgp' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1 3 10 11 1 7 0 6 2 3 9 | 4 4 8 5\n");

    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "p.pcm")] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        ok(&d, &[flag, "-fmodule-file=imgp=m.pcm", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-fsyntax-only", "-fmodule-file=imgp=p.pcm", "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    assert!(errs[0].contains("p.cppm:10:"), "{}", errs[0]);
    assert!(
        errs[0].contains("in instantiation of function template specialization"),
        "{}",
        errs[0]
    );
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
}

const IMGCS: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-cspec.cppm");
const IMGCS_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-class-spec-run.cpp");

/// WP-1283 (§11.11 "Templates as patterns"): explicit and partial class
/// template specializations come from the image. With the unit's source
/// blanked, an importer still matches and instantiates them, its IR is
/// the replay's, and an error inside an imported partial
/// specialization's pattern is diagnosed exactly as after a replay, at
/// the array declarator's `[` in the module.
#[test]
fn kind2_declaration_image_class_specs() {
    let d = scratch("image-class-specs");
    std::fs::write(d.join("c.cppm"), IMGCS).unwrap();
    std::fs::write(d.join("u.cpp"), IMGCS_RUN).unwrap();
    std::fs::write(
        d.join("err.cpp"),
        "import imgcs;\ncs::E<void *> e;\ncs::B<void> b;\ncs::B<int> c;\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "c.cppm", "-o", "c.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    ok(&d, &["-c", "c.pcm", "-o", "c.o"]);
    blank_source(&d, "c.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgcs=blank.pcm", "u.cpp", "c.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imgcs' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "9 40 5 3 2 0 8\n");

    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "c.pcm")] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        ok(&d, &[flag, "-fmodule-file=imgcs=m.pcm", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-fsyntax-only", "-fmodule-file=imgcs=c.pcm", "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    assert!(
        errs[0].contains("c.cppm:30:41: error: array has incomplete element type"),
        "{}",
        errs[0]
    );
    assert!(errs[0].contains("in instantiation of template class 'cs::E<void *>'"), "{}", errs[0]);
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
}

const IMGMT: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-membertempl.cppm");
const IMGMT_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-member-template-run.cpp");

/// WP-1292 (§11.11 "Member templates"): member function and class
/// templates, their out-of-line definitions (nested heads included) and
/// templates whose definition inherits a declaration's default arguments
/// come from the image. With the unit's source blanked, an importer still
/// instantiates them, its IR is the replay's, and an error inside an
/// imported member template's pattern is diagnosed exactly as after a
/// replay.
#[test]
fn kind2_declaration_image_member_templates() {
    let d = scratch("image-member-templates");
    std::fs::write(d.join("m.cppm"), IMGMT).unwrap();
    std::fs::write(d.join("u.cpp"), IMGMT_RUN).unwrap();
    std::fs::write(d.join("err.cpp"), "import imgmt;\nint x = mt::Bad<int>::h(0);\n").unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    ok(&d, &["-c", "m.pcm", "-o", "m.o"]);
    blank_source(&d, "m.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgmt=blank.pcm", "u.cpp", "m.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imgmt' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1 8 7 2 17 7 26 9 5 12 6 1\n");

    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "m.pcm")] {
        std::fs::copy(d.join(pcm), d.join("x.pcm")).unwrap();
        ok(&d, &[flag, "-fmodule-file=imgmt=x.pcm", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-fsyntax-only", "-fmodule-file=imgmt=m.pcm", "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    assert!(
        errs[0]
            .contains("m.cppm:57:50: error: member reference base type 'int' is not a structure"),
        "{}",
        errs[0]
    );
    assert!(
        errs[0].contains(
            "in instantiation of function template specialization 'mt::Bad<int>::h<int>'"
        ),
        "{}",
        errs[0]
    );
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
}

/// WP-1292 (§11.11 "Polymorphic class templates and pack bases",
/// "Friends", "Implicit members"): with the unit's source blanked, an
/// importer still instantiates polymorphic class templates and
/// pack-expansion bases, finds hidden friends by argument-dependent
/// lookup, lets befriended classes read private members and declares the
/// implicit members that need overload resolution, and its IR is the
/// replay's.
#[test]
fn kind2_declaration_image_polymorphic_templates_friends_and_implicit_members() {
    for (name, module, user, stdout) in [
        (
            "imgpoly",
            include_str!("../../../tests/conformance/module.interface/Inputs/img-polytempl.cppm"),
            include_str!("../../../tests/conformance/module.interface/image-poly-template-run.cpp"),
            "9 4 11 13 17 2 3\n",
        ),
        (
            "imgfr",
            include_str!("../../../tests/conformance/module.interface/Inputs/img-friend.cppm"),
            include_str!("../../../tests/conformance/module.interface/image-friend-run.cpp"),
            "1 0 12 105 6 5 0\n",
        ),
        // WP-1307: friend templates and friends of class templates.
        (
            "imgft",
            include_str!(
                "../../../tests/conformance/module.interface/Inputs/img-friend-template.cppm"
            ),
            include_str!(
                "../../../tests/conformance/module.interface/image-friend-template-run.cpp"
            ),
            "6 18 105 9 | 1 97 0 0 5 9 15\n",
        ),
        // WP-1307: enumerator values of typedef and `bool` types.
        (
            "imgev",
            include_str!("../../../tests/conformance/module.interface/Inputs/img-enum-values.cppm"),
            include_str!("../../../tests/conformance/module.interface/image-enum-values-run.cpp"),
            "1 255 -300 7 3 256 1\n",
        ),
        // WP-1307: explicit instantiation declarations and definitions.
        (
            "imgei",
            include_str!(
                "../../../tests/conformance/module.interface/Inputs/img-explicit-inst.cppm"
            ),
            include_str!("../../../tests/conformance/module.interface/image-explicit-inst-run.cpp"),
            "4 5 400 500 12 97 15 2\n",
        ),
        // WP-1307: static assertions in class templates.
        (
            "imgsat",
            include_str!(
                "../../../tests/conformance/module.interface/Inputs/img-static-assert.cppm"
            ),
            include_str!("../../../tests/conformance/module.interface/image-static-assert-run.cpp"),
            "7 5 2\n",
        ),
        // WP-1307: variable template partial and explicit specializations.
        (
            "imgvs",
            include_str!("../../../tests/conformance/module.interface/Inputs/img-var-spec.cppm"),
            include_str!("../../../tests/conformance/module.interface/image-var-spec-run.cpp"),
            "7 1 1 2\n",
        ),
        // WP-1307: out-of-line members of a partial specialization.
        (
            "imgop",
            include_str!(
                "../../../tests/conformance/module.interface/Inputs/img-partial-member.cppm"
            ),
            include_str!(
                "../../../tests/conformance/module.interface/image-partial-member-run.cpp"
            ),
            "10 5 2\n",
        ),
        // WP-1307: a specialization named before its template's definition.
        (
            "aft",
            include_str!(
                "../../../tests/conformance/module.unit/Inputs/alias-forward-template.cppm"
            ),
            include_str!("../../../tests/conformance/module.unit/alias-forward-template.cpp"),
            "",
        ),
        (
            "imgim",
            include_str!("../../../tests/conformance/module.interface/Inputs/img-implicit.cppm"),
            include_str!(
                "../../../tests/conformance/module.interface/image-implicit-members-run.cpp"
            ),
            "3 3 4 5 1\n",
        ),
    ] {
        let d = scratch(&format!("image-{name}"));
        std::fs::write(d.join("m.cppm"), module).unwrap();
        std::fs::write(d.join("u.cpp"), user).unwrap();
        let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
        ok(&d, &["-c", "m.pcm", "-o", "m.o"]);
        blank_source(&d, "m.pcm", "blank.pcm");

        let file = format!("-fmodule-file={name}=blank.pcm");
        let notes = image_notes(&d, &[&file, "u.cpp", "m.o", "-o", "u"]);
        assert_eq!(notes, [format!("note: imported '{name}' from its declaration image")]);
        let out = Command::new(d.join("u")).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), stdout);

        let mut irs = Vec::new();
        for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "m.pcm")] {
            std::fs::copy(d.join(pcm), d.join("x.pcm")).unwrap();
            let file = format!("-fmodule-file={name}=x.pcm");
            ok(&d, &[flag, &file, "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
            irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
        }
        assert!(irs[0] == irs[1], "{name}: IR differs between the image and the replay");
    }
}

/// WP-1307 (§11.11 "Friends"): the unit of friend templates and friends
/// of class templates is written with an image, and an importer's
/// access and lookup errors against it (private members named outside
/// the friends, hidden friends named by qualified names) are the
/// replay's.
#[test]
fn kind2_declaration_image_friend_templates_errors() {
    let d = scratch("image-friend-templates-errors");
    std::fs::write(
        d.join("m.cppm"),
        include_str!("../../../tests/conformance/module.interface/Inputs/img-friend-template.cppm"),
    )
    .unwrap();
    std::fs::write(
        d.join("u.cpp"),
        include_str!(
            "../../../tests/conformance/module.interface/image-friend-template-errors.cpp"
        ),
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-fsyntax-only", "-fmodule-file=imgft=m.pcm", "u.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    assert!(errs[0].contains("no member named 'peek' in namespace 'ft'"), "{}", errs[0]);
    assert!(errs[0].contains("'p' is a private member of '"), "{}", errs[0]);
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
}

/// WP-1283, WP-1307: a static assertion in a class template is checked
/// again by each instantiation; the image carries it as a member, and an
/// importer rejects a failing instantiation exactly as after a replay
/// (the image once dropped the assertion silently).
#[test]
fn kind2_declaration_image_static_assert_in_template() {
    let d = scratch("image-static-assert");
    std::fs::write(
        d.join("s.cppm"),
        "export module imgsa;\nexport namespace sa {\n\
         template <class T> struct P { static_assert(sizeof(T) > 1, \"P needs a wide T\"); };\n\
         template <class T> struct E { };\n\
         template <class T> struct E<T *> { static_assert(sizeof(T) > 1, \"E needs a wide T\"); int x; };\n\
         }\n",
    )
    .unwrap();
    std::fs::write(
        d.join("u.cpp"),
        "import imgsa;\nsa::P<short> a;\nsa::P<char> p;\nsa::E<char *> e;\nsa::E<long *> b;\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "s.cppm", "-o", "s.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-v", "-fsyntax-only", "-fmodule-file=imgsa=s.pcm", "u.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    assert!(errs[0].contains("s.cppm:3:45: error: static assertion failed"), "{}", errs[0]);
    assert!(errs[0].contains("E needs a wide T"), "{}", errs[0]);
    assert!(errs[0].contains("note: imported 'imgsa' from its declaration image"), "{}", errs[0]);
    let diags = |s: &str| -> Vec<String> {
        s.lines().filter(|l| !l.starts_with("note: ")).map(String::from).collect()
    };
    assert_eq!(
        diags(&errs[0]),
        diags(&errs[1]),
        "diagnostics differ between the image and the replay"
    );
}

/// The writer's `-v` line for a module that gets no declaration image.
const NO_IMAGE: &str = "(no declaration image: a global module fragment)";

/// How `cell`'s importer (stderr `user`) got the module that `writer`
/// describes: with the note `route` through or past the declaration image,
/// or without one ([`NO_IMAGE`], or no image asked for: `None`).
fn assert_import_route(cell: &str, writer: &str, user: &str, route: Option<&str>) {
    let imported: Vec<&str> = user
        .lines()
        .filter(|l| l.starts_with("note: imported '") || l.starts_with("note: replayed '"))
        .collect();
    let note = route.filter(|r| *r != NO_IMAGE);
    assert_eq!(imported, Vec::from_iter(note), "{cell}");
    let has_image = writer.contains("with a declaration image of ");
    assert_eq!(has_image, note.is_some(), "{cell}\n{writer}");
    assert_eq!(writer.contains(NO_IMAGE), route == Some(NO_IMAGE), "{cell}\n{writer}");
}

/// WP-5769, [dcl.fct.default]/4: the friend of an imported class template
/// adds a default argument to a function (template) declared elsewhere in
/// the module or by the importer. Replay and declaration image agree, at
/// both levels, and a friend whose class no one completes is not diagnosed.
/// Every cell asserts how the importer got the module. The two that merge
/// the friend of two copies of a header cannot use an image: a module with
/// a global module fragment has none, and an importer that has seen the
/// class replays; "completed" meets one friend twice through the image.
#[test]
fn friend_default_argument_added_to_an_imported_declaration() {
    const ADDED: &str = "default arguments cannot be added to a function template that has already";
    const ONLY: &str = "friend declaration specifying a default argument must be the only";
    const FOREIGN: &str = "declaration of 'probe' in module m follows declaration in the global";
    const IMAGE: &str = "note: imported 'm' from its declaration image";
    const SEEN: &str = "note: replayed 'm': its image declares 'K', already seen";
    // The declaration `probe`, the friend, and a friend without a default
    // argument, as a template and as a function.
    let forms = [
        (
            "template <class U> int probe(U, int);",
            "template <class U> friend int probe(U, int = 1) { return 1; }",
            "template <class U> friend int probe(U, int);",
            ADDED,
        ),
        (
            "int probe(int, int);",
            "friend int probe(T, int = 1) { return 1; }",
            "friend int probe(T, int);",
            ONLY,
        ),
    ];
    for (decl, friend, plain, added) in forms {
        let class = format!("template <class T> struct K {{ {friend} }};");
        let purview = format!("export module m;\nexport {class}\n");
        let linkage = format!("export module m;\nextern \"C++\" {{ export {class} }}\n");
        let fragment = "module;\n#include \"k.h\"\nexport module m;\nexport using ::K;\n\
                        export inline K<int> m;\n"
            .to_owned();
        let use_k = "import m;\nK<int> k;\n".to_owned();
        let after_header = "#include \"k.h\"\nK<int> a;\nimport m;\nK<int> b;\n".to_owned();
        // The module, the importer, the errors expected, and how an importer
        // of the module written with an image gets it.
        let cells: [(&str, String, String, &[&str], &str); 11] = [
            ("exported", format!("{purview}export {decl}\n"), use_k.clone(), &[added], IMAGE),
            ("reachable", format!("{purview}{decl}\n"), use_k.clone(), &[added], IMAGE),
            (
                "language-linkage",
                linkage.clone(),
                format!("import m;\n{decl}\nK<int> k;\n"),
                &[added],
                IMAGE,
            ),
            // Another entity's declaration: the one error about that.
            (
                "attached",
                purview.clone(),
                format!("import m;\n{decl}\nK<int> k;\n"),
                &[FOREIGN],
                IMAGE,
            ),
            // The importer instantiates both friends: the earlier one is
            // attached to `m` as well, where its class is written.
            (
                "earlier-friend",
                format!("{purview}export template <class T> struct L {{ {plain} }};\n"),
                "import m;\nL<int> l;\nK<int> k;\n".to_owned(),
                &[added],
                IMAGE,
            ),
            ("no-other", purview.clone(), use_k.clone(), &[], IMAGE),
            ("uncompleted", format!("{purview}{decl}\n"), "import m;\n".to_owned(), &[], IMAGE),
            ("completed", format!("{purview}export inline K<int> i;\n"), use_k, &[], IMAGE),
            // The friend the module instantiated keeps its default argument.
            (
                "declared-later",
                format!("{linkage}export inline K<int> i;\n"),
                format!("import m;\n{decl}\n"),
                &[ONLY],
                IMAGE,
            ),
            ("merged", fragment, after_header.clone(), &[], NO_IMAGE),
            ("seen", format!("{linkage}export inline K<int> i;\n"), after_header, &[], SEEN),
        ];
        for (name, module, user, expected, route) in cells {
            let d = scratch("friend-default-argument");
            std::fs::write(d.join("k.h"), format!("#pragma once\n{class}\n")).unwrap();
            std::fs::write(d.join("m.cppm"), module).unwrap();
            std::fs::write(d.join("u.cpp"), user).unwrap();
            for level in ["-fclang-compat=22", "-fclang-compat=19"] {
                for image in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
                    let cell = format!("{name} {level} {image} {decl}");
                    let w =
                        kiln(&d, &[level, image, "-v", "--precompile", "m.cppm", "-o", "m.pcm"]);
                    assert_eq!(w.code, 0, "{cell}\n{}", w.stderr);
                    let e = kiln(
                        &d,
                        &[level, image, "-v", "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"],
                    );
                    let wanted = (image == "-fkiln-bmi-image").then_some(route);
                    assert_import_route(&cell, &w.stderr, &e.stderr, wanted);
                    let errors: Vec<&str> =
                        e.stderr.lines().filter(|l| l.contains(" error: ")).collect();
                    let as_expected = errors.len() == expected.len()
                        && errors.iter().zip(expected).all(|(l, x)| l.contains(x));
                    assert!(as_expected, "{cell}\n{}", e.stderr);
                    assert_eq!(e.code, i32::from(!expected.is_empty()), "{cell}\n{}", e.stderr);
                }
            }
        }
    }
}

const IMGA: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-alias.cppm");
const IMGA_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-alias-run.cpp");

/// WP-1279 (§11.11 "Templates as patterns"): alias templates come from
/// the image, with their `using` keyword. With the unit's source blanked,
/// an importer still substitutes and deduces through them, its IR is the
/// replay's, and an error in an alias's substitution is diagnosed exactly
/// as after a replay, at the alias's `using` in the module.
#[test]
fn kind2_declaration_image_alias_templates() {
    let d = scratch("image-alias");
    std::fs::write(d.join("a.cppm"), IMGA).unwrap();
    std::fs::write(d.join("u.cpp"), IMGA_RUN).unwrap();
    std::fs::write(
        d.join("err.cpp"),
        "import imga;\nia::Ptr<int &> p;\nia::Arr3<void> a;\n\
         int x = ia::unbox(3);\nia::Fn<int, int> f;\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "a.cppm", "-o", "a.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    ok(&d, &["-c", "a.pcm", "-o", "a.o"]);
    blank_source(&d, "a.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imga=blank.pcm", "u.cpp", "a.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imga' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "7 5 9 8 3\n");

    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "a.pcm")] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        ok(&d, &[flag, "-fmodule-file=imga=m.pcm", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-fsyntax-only", "-fmodule-file=imga=a.pcm", "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    for want in ["a.cppm:4:20: error", "a.cppm:6:20: error", "a.cppm:11:20: note"] {
        assert!(errs[0].contains(want), "{want}: {}", errs[0]);
    }
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
}

const IMGV: &str = include_str!("../../../tests/conformance/module.interface/Inputs/img-var.cppm");
const IMGV_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-var-run.cpp");

/// WP-1279 (§11.11 "Templates as patterns"): variable templates come
/// from the image. With the unit's source blanked, an importer still
/// instantiates them, its IR is the replay's, and an error in an
/// instantiated initializer is diagnosed exactly as after a replay, in
/// the module, under the importer's instantiation note.
#[test]
fn kind2_declaration_image_variable_templates() {
    let d = scratch("image-var");
    std::fs::write(d.join("v.cppm"), IMGV).unwrap();
    std::fs::write(d.join("u.cpp"), IMGV_RUN).unwrap();
    std::fs::write(
        d.join("err.cpp"),
        "import imgv;\nint a = iv::size<void>;\nstruct S {};\nS b = iv::pi<S>;\n\
         int c = iv::sq<1, 2>;\nint d = iv::twice<S>;\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "v.cppm", "-o", "v.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    ok(&d, &["-c", "v.pcm", "-o", "v.o"]);
    blank_source(&d, "v.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgv=blank.pcm", "u.cpp", "v.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imgv' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1 314 25 0 0 5\n");

    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "v.pcm")] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        ok(&d, &[flag, "-fmodule-file=imgv=m.pcm", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-fsyntax-only", "-fmodule-file=imgv=v.pcm", "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    for want in [
        "v.cppm:3:41: error",
        "in instantiation of variable template specialization 'iv::pi<S>'",
        "v.cppm:7:32: note",
    ] {
        assert!(errs[0].contains(want), "{want}: {}", errs[0]);
    }
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
}

const IMGL: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-lookup.cppm");
const IMGL_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-lookup-run.cpp");

/// WP-1279: patterns calling unresolved names (overload sets, qualified
/// names, explicit template arguments, variable templates, operators,
/// argument-dependent lookup, folds) are carried by the image. With the
/// unit's source blanked, an importer still instantiates and runs them,
/// its IR is the replay's, and errors inside an instantiated pattern
/// point into the module with the replay's instantiation notes.
#[test]
fn kind2_declaration_image_unresolved_names() {
    let d = scratch("image-lookup");
    std::fs::write(d.join("l.cppm"), IMGL).unwrap();
    std::fs::write(d.join("u.cpp"), IMGL_RUN).unwrap();
    std::fs::write(
        d.join("err.cpp"),
        "import imgu;\nstruct V {};\nint a = iu::call(nullptr);\nint b = iu::adl(V{});\n\
         int c = iu::expl<V>(V{});\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "l.cppm", "-o", "l.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    ok(&d, &["-c", "l.pcm", "-o", "l.o"]);
    blank_source(&d, "l.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgu=blank.pcm", "u.cpp", "l.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imgu' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "2 3 6 8 3 5 6 70 5 10\n");

    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "l.pcm")] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        ok(&d, &[flag, "-fmodule-file=imgu=m.pcm", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-fsyntax-only", "-fmodule-file=imgu=l.pcm", "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    for want in [
        "l.cppm:7:54: error: no matching function for call to 'f'",
        "l.cppm:16:52: error: no matching function for call to 'h'",
        "l.cppm:5:50: error",
        "in instantiation of function template specialization 'iu::call<std::nullptr_t>'",
        "err.cpp:5:5: error: no viable conversion from 'V' to 'int'",
    ] {
        assert!(errs[0].contains(want), "{want}: {}", errs[0]);
    }
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
}

const IMGG: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-generic.cppm");
const IMGG_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-generic-run.cpp");

/// WP-1132: bodies using `_Generic` (expression and type-name controls,
/// type and `default` associations, dependent controls, association
/// types and selections) and `__builtin_choose_expr` (constant and
/// dependent conditions, lvalue arms) are carried by the image, with no
/// fallback reason. With the unit's source blanked, an importer still
/// evaluates, instantiates and runs them, and its IR is the replay's.
#[test]
fn kind2_declaration_image_generic_and_choose() {
    let d = scratch("image-generic");
    std::fs::write(d.join("g.cppm"), IMGG).unwrap();
    std::fs::write(d.join("u.cpp"), IMGG_RUN).unwrap();
    // The type-name control form (kiln only: clang 19 crashes on it in a
    // module interface, so the corpus test leaves it out).
    std::fs::write(
        d.join("t.cppm"),
        "export module gt;\n\
         export constexpr int qual_tag() { return _Generic(const int, const int: 4, int: 0, default: 9); }\n\
         export template <class T> constexpr int ttag() { return _Generic(T, int: 10, default: 20); }\n\
         export template <class T> constexpr int ctag(T v) { return _Generic(v, T: 1, default: 2); }\n",
    )
    .unwrap();
    std::fs::write(
        d.join("tu.cpp"),
        "import gt;\n\
         static_assert(qual_tag() == 4 && ttag<int>() == 10 && ttag<char>() == 20 && ctag(1) == 1);\n\
         int main() { return ttag<long>() + qual_tag() + ctag('a') == 25 ? 0 : 1; }\n",
    )
    .unwrap();
    for (src, pcm, decls) in [("g.cppm", "g.pcm", 27), ("t.cppm", "t.pcm", 10)] {
        let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", src, "-o", pcm]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        let carried = format!("with a declaration image of {decls} declarations");
        assert!(o.stderr.contains(&carried), "{src}: {}", o.stderr);
        assert!(!o.stderr.contains("no declaration image"), "{src}: {}", o.stderr);
    }
    ok(&d, &["-c", "g.pcm", "-o", "g.o"]);
    ok(&d, &["-c", "t.pcm", "-o", "t.o"]);
    blank_source(&d, "g.pcm", "gblank.pcm");
    blank_source(&d, "t.pcm", "tblank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgg=gblank.pcm", "u.cpp", "g.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imgg' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "1 3 14 | 9 7 | 1 2 3 0 1 0 | 5 | 6 60 6 | 8 | 100 100\n"
    );
    let notes = image_notes(&d, &["-fmodule-file=gt=tblank.pcm", "tu.cpp", "t.o", "-o", "tu"]);
    assert_eq!(notes, ["note: imported 'gt' from its declaration image"]);
    assert!(Command::new(d.join("tu")).status().unwrap().success(), "type-name controls");

    // The same IR from the image (blank source) as from the replay.
    for (m, user, blank, real) in
        [("imgg", "u.cpp", "gblank.pcm", "g.pcm"), ("gt", "tu.cpp", "tblank.pcm", "t.pcm")]
    {
        let mut irs = Vec::new();
        for (flag, pcm) in [("-fkiln-bmi-image", blank), ("-fno-kiln-bmi-image", real)] {
            std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
            let mf = format!("-fmodule-file={m}=m.pcm");
            ok(&d, &[flag, &mf, "-S", "-emit-llvm", user, "-o", "u.ll"]);
            irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
        }
        assert!(irs[0] == irs[1], "{m}: IR differs between the image and the replay");
    }
}

const IMGCT: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-class-template.cppm");
const IMGCT_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-class-template-run.cpp");

/// Stage S4 (§11.11 "Class template patterns", WP-1139): class templates
/// come from the image as patterns, with members defined in the class and
/// out of line, static data members, nested types, default arguments and
/// dependent bases. With the unit's source blanked, an importer still
/// instantiates them, its IR is the replay's, the interface's own
/// specializations keep their carried constants, and an ill-formed
/// member instantiation is diagnosed exactly as after a replay.
#[test]
fn kind2_declaration_image_class_templates() {
    let d = scratch("image-class-templates");
    std::fs::write(d.join("t.cppm"), IMGCT).unwrap();
    std::fs::write(d.join("u.cpp"), IMGCT_RUN).unwrap();
    std::fs::write(
        d.join("err.cpp"),
        "import imgct;\nstruct S {};\n\
         int main() { ct::Box<S> b{}; b.twice(); return ct::Derived<S>{}.dy(); }\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "t.cppm", "-o", "t.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of 73 declarations"), "{}", o.stderr);
    ok(&d, &["-c", "t.pcm", "-o", "t.o"]);
    blank_source(&d, "t.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgct=blank.pcm", "u.cpp", "t.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imgct' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "8 7 4 3 9 9 1 6 12 6766 6765 | 8 2.5 4\n");

    // The same IR from the image (blank source) as from the replay.
    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "t.pcm")] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        let m = "-fmodule-file=imgct=m.pcm";
        ok(&d, &[flag, m, "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
        // `Heavy<int>::get`'s `k` is the interface's carried constant:
        // the importer evaluates nothing of the module's.
        ok(&d, &[flag, m, "-fsyntax-only", "-fconstexpr-report=r.json", "u.cpp"]);
        let fib: u64 = report(&d.join("r.json"))
            .iter()
            .filter(|(l, _)| l.starts_with("t.cppm:"))
            .map(|(_, s)| s)
            .sum();
        assert!(fib < 1_000, "{flag}: re-evaluated fib(20): {fib} steps");
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    // Member instantiation diagnostics, with the real source: identical.
    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[flag, "-fsyntax-only", "-fmodule-file=imgct=t.pcm", "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    assert!(errs[0].contains("in instantiation of member function"), "{}", errs[0]);
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
}

/// WP-1096, WP-1162 (§11.11 "Part 2a", "ODR merging"): the gate counts
/// only identifiers that reached the parser at global namespace scope,
/// against only the image's global-scope names. So a namespace named like
/// its module (plain or dotted) is built from the image, as is a unit
/// whose names the importer spelled only in a macro, as members, in its
/// own namespace or as locals, or declared in another scope; a real
/// earlier declaration of an image's global-scope name still replays (also
/// inside a linkage specification, an enumeration or an inline
/// namespace), as do a second image declaring the same name and a global
/// module fragment's declaration of it.
#[test]
fn kind2_image_gate_module_names() {
    let d = scratch("image-gate");
    let w = |n: &str, t: &str| std::fs::write(d.join(n), t).unwrap();
    w(
        "m.cppm",
        "export module m;\n\
         export namespace m { constexpr int f() { return 40; } int g() { return 2; } }\n",
    );
    w(
        "ab.cppm",
        "export module a.b;\n\
         export namespace a { namespace b { consteval int h() { return 2; } } }\n",
    );
    w("n.cppm", "export module n;\nexport namespace m { inline int k() { return 1; } }\n");
    w("hm.h", "namespace m { inline int z() { return 1; } }\n");
    for (src, pcm) in [("m.cppm", "m.pcm"), ("ab.cppm", "ab.pcm"), ("n.cppm", "n.pcm")] {
        ok(&d, &["-fkiln-bmi-image", "--precompile", src, "-o", pcm]);
    }
    blank_source(&d, "m.pcm", "mb.pcm");
    blank_source(&d, "ab.pcm", "abb.pcm");
    let (m, mb, abb, n) = (
        "-fmodule-file=m=m.pcm",
        "-fmodule-file=m=mb.pcm",
        "-fmodule-file=a.b=abb.pcm",
        "-fmodule-file=n=n.pcm",
    );
    let image = |k: &str| vec![format!("note: imported '{k}' from its declaration image")];
    let replay = |k: &str, name: &str| {
        vec![format!("note: replayed '{k}': its image declares '{name}', already seen")]
    };

    // The module's own namespace: the image alone builds the program.
    w(
        "u.cpp",
        "import m;\nstatic_assert(m::f() == 40);\n\
         int main() { return m::f() + m::g() == 42 ? 0 : 1; }\n",
    );
    assert_eq!(image_notes(&d, &["-fsyntax-only", mb, "u.cpp"]), image("m"));
    ok(&d, &["-c", "m.pcm", "-o", "m.o"]);
    ok(&d, &["-fkiln-bmi-image", mb, "u.cpp", "m.o", "-o", "u"]);
    assert!(Command::new(d.join("u")).status().unwrap().success(), "program from the image");
    // A dotted name: both components name namespaces of the unit.
    w("uab.cpp", "import a.b;\nstatic_assert(a::b::h() == 2);\n");
    assert_eq!(image_notes(&d, &["-fsyntax-only", abb, "uab.cpp"]), image("a.b"));
    // An implementation unit's implicit import of its interface.
    w("impl.cpp", "module m;\nnamespace m { int k() { return f() + g(); } }\n");
    assert_eq!(image_notes(&d, &["-fsyntax-only", mb, "impl.cpp"]), image("m"));

    // True clashes replay: the importer's namespace, its variable,
    // another image's namespace, a global module fragment's namespace.
    w("c1.cpp", "namespace m { int mine(); }\nimport m;\nint main() { return m::f() - 40; }\n");
    assert_eq!(image_notes(&d, &["-fsyntax-only", m, "c1.cpp"]), replay("m", "m"));
    // `::g` is no redeclaration of the image's `m::g`.
    w("c2.cpp", "int g;\nimport m;\nint main() { return m::f() - 40 + g; }\n");
    assert_eq!(image_notes(&d, &["-fsyntax-only", m, "c2.cpp"]), image("m"));
    w("c3.cpp", "import m;\nimport n;\nint main() { return m::f() + m::k() - 41; }\n");
    let notes = image_notes(&d, &["-fsyntax-only", m, n, "c3.cpp"]);
    assert_eq!(notes, [image("m"), replay("n", "m")].concat());
    w(
        "c4.cppm",
        "module;\n#include \"hm.h\"\nexport module x;\nimport m;\n\
         export int xx() { return m::z() + m::f(); }\n",
    );
    let notes = image_notes(&d, &["--precompile", m, "c4.cppm", "-o", "x.pcm"]);
    assert_eq!(notes, replay("m", "m"));

    // WP-1162: `m` spelled without a global-scope declaration of it.
    let tail = "import m;\nint main() { return m::f() - 40; }\n";
    for (idx, head) in [
        "#define M m::f\n",
        "struct S { int m; };\n",
        "namespace o { namespace m { int k; } }\n",
        "void z() { int m = 0; (void)m; }\n",
        "int arr[] = { [] { int m = 1; return m; }() };\n",
    ]
    .into_iter()
    .enumerate()
    {
        let file = format!("s{idx}.cpp");
        w(&file, &format!("{head}{tail}"));
        let notes = image_notes(&d, &["-fsyntax-only", m, &file]);
        assert_eq!(notes, image("m"), "{head}");
    }
    // ... and with one at global scope, however it is nested.
    for (idx, head) in [
        "extern \"C++\" { namespace m { int k; } }\n",
        "inline namespace v { namespace m { int k; } }\n",
        "namespace { namespace m { int k; } }\n",
        "enum { m };\n",
        "struct T {};\nusing m = T;\n",
    ]
    .into_iter()
    .enumerate()
    {
        let file = format!("r{idx}.cpp");
        w(&file, &format!("{head}{tail}"));
        let out = kiln(&d, &["-v", "-fkiln-bmi-image", "-fsyntax-only", m, &file]);
        let notes: Vec<&str> =
            out.stderr.lines().filter(|l| l.starts_with("note: replayed '")).collect();
        assert_eq!(notes, replay("m", "m"), "{head}: {}", out.stderr);
    }
}

/// WP-1162 (§11.11 "Part 2a", "ODR merging"): the corpus pair over
/// `img-gate-scope.cppm`. Names spelled before the import without a
/// global-scope declaration use the image; a global overload and a
/// reopened namespace replay.
#[test]
fn kind2_image_gate_scopes() {
    let d = scratch("image-gate-scopes");
    std::fs::write(d.join("s.cppm"), IMGS).unwrap();
    std::fs::write(d.join("scope.cpp"), IMGS_SCOPE).unwrap();
    std::fs::write(d.join("over.cpp"), IMGS_OVER).unwrap();
    ok(&d, &["-fkiln-bmi-image", "--precompile", "s.cppm", "-o", "s.pcm"]);
    let m = "-fmodule-file=imgs=s.pcm";
    let notes = image_notes(&d, &["-fsyntax-only", m, "scope.cpp"]);
    assert_eq!(notes, ["note: imported 'imgs' from its declaration image"]);
    let notes = image_notes(&d, &["-fsyntax-only", m, "over.cpp"]);
    assert_eq!(notes, ["note: replayed 'imgs': its image declares 'twice', already seen"]);
}

const IMGS: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-gate-scope.cppm");
const IMGS_SCOPE: &str =
    include_str!("../../../tests/conformance/module.interface/image-gate-scope-run.cpp");
const IMGS_OVER: &str =
    include_str!("../../../tests/conformance/module.interface/image-gate-overload-run.cpp");

/// Stage S3 (§11.11 "Part 2a", WP-1065): non-template classes, their
/// members, bases, constructors, destructor and implicit special members
/// come from the image alone. With the unit's source blanked in the
/// capsule, an importer still derives from, constant-evaluates and runs
/// them.
#[test]
fn kind2_declaration_image_classes() {
    let d = scratch("image-classes");
    let src = "export module c;\n\
               namespace n {\n\
               export struct P { int x = 1, y = 2; constexpr P() = default;\n\
                 constexpr P(int a, int b) : x(a), y(b) {}\n\
                 constexpr P operator+(const P &o) const { return {x + o.x, y + o.y}; }\n\
                 static constexpr int kDims = 2; static int made; };\n\
               int P::made = 0;\n\
               export class C { public: struct Step { long by = 1; };\n\
                 constexpr C &tick(Step s) { v += s.by; return *this; }\n\
                 constexpr C &tick() { return tick(Step{}); }\n\
                 constexpr long get() const { return v; } int twice() const;\n\
                 private: long v = 0; };\n\
               int C::twice() const { return int(v) * 2; }\n\
               export struct B1 { int b = 3; };\n\
               export struct F final : B1 {};\n\
               export struct D : B1 { P p; constexpr int sum() const { return b + p.x + p.y; } };\n\
               export long trace = 0;\n\
               export struct T { int id; explicit T(int i) : id(i) {} ~T() { trace = trace * 10 + id; } };\n\
               export constexpr P kP = P(3, 4) + P();\n\
               export constexpr long kTicks = C().tick().tick(C::Step{5}).get();\n\
               }\n";
    std::fs::write(d.join("c.cppm"), src).unwrap();
    std::fs::write(
        d.join("u.cpp"),
        "import c;\n\
         using namespace n;\n\
         static_assert(kP.x == 4 && kP.y == 6 && kTicks == 6 && P::kDims == 2 && D().sum() == 6);\n\
         struct E : D { constexpr int all() const { return sum() + 1; } };\n\
         static_assert(E().all() == 7 && sizeof(E) == 3 * sizeof(int) && F().b == 3);\n\
         int main() { { T t(4); (void)T(5).id; } C c; c.tick(); P::made += 1;\n\
           return trace == 54 && c.twice() == 2 && P::made == 1 && E().all() == 7 ? 0 : 1; }\n",
    )
    .unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "c.cppm", "-o", "c.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    ok(&d, &["-c", "c.pcm", "-o", "c.o"]);
    blank_source(&d, "c.pcm", "blank.pcm");
    let notes = image_notes(&d, &["-fsyntax-only", "-fmodule-file=c=blank.pcm", "u.cpp"]);
    assert_eq!(notes, ["note: imported 'c' from its declaration image"]);
    ok(&d, &["-fkiln-bmi-image", "-fmodule-file=c=blank.pcm", "u.cpp", "c.o", "-o", "u"]);
    assert!(Command::new(d.join("u")).status().unwrap().success(), "program from the image");
    let o = kiln(&d, &["-fsyntax-only", "-fmodule-file=c=blank.pcm", "u.cpp"]);
    assert_eq!(o.code, 1, "replaying a blank source fails: {}", o.stderr);
}

const IMGP: &str = include_str!("../../../tests/conformance/module.interface/Inputs/img-poly.cppm");
const IMGP_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-poly-run.cpp");

/// The vtable, VTT, construction-vtable, RTTI and thunk lines of `ir`
/// (their symbols and linkage), sorted.
fn vtable_lines(ir: &str) -> Vec<&str> {
    let mut v: Vec<&str> = ir
        .lines()
        .filter(|l| {
            ["@_ZTV", "@_ZTT", "@_ZTC", "@_ZTI", "@_ZTS"].iter().any(|p| l.starts_with(p))
                || (l.starts_with("define ") || l.starts_with("declare "))
                    && (l.contains("@_ZTh") || l.contains("@_ZTv"))
        })
        .collect();
    v.sort_unstable();
    v
}

/// Stage S3 (§11.11 "Classes (S3)", WP-1120): polymorphic classes come
/// from the image: virtual and pure virtual functions, overriders,
/// `final`, virtual destructors, a key function defined in the unit, a
/// diamond of virtual bases and an inline-only polymorphic class. With
/// the unit's source blanked, the importer runs them, and its IR (vtables,
/// VTTs, RTTI and thunks with their linkage, [class.virtual], Itanium
/// key-function placement) is the replay's and a kind-1 import's.
#[test]
fn kind2_declaration_image_polymorphic() {
    let d = scratch("image-polymorphic");
    std::fs::write(d.join("p.cppm"), IMGP).unwrap();
    std::fs::write(d.join("u.cpp"), IMGP_RUN).unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "p.cppm", "-o", "p.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    assert!(!o.stderr.contains("no declaration image"), "{}", o.stderr);
    ok(&d, &["-c", "p.pcm", "-o", "p.o"]);
    ok(&d, &["-fkiln-bmi-kind=1", "--precompile", "p.cppm", "-o", "k1.pcm"]);
    blank_source(&d, "p.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgp=blank.pcm", "u.cpp", "p.o", "-o", "u"]);
    assert_eq!(notes, ["note: imported 'imgp' from its declaration image"]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "animal 0 0, dog 4 8, animal 2 4, puppy 4 8, 1211321 | 9 18 | 117 117 117 21 7 | 6 2\n"
    );

    // The same IR from the image (blank source), the replay and kind 1.
    let mut irs = Vec::new();
    for (flag, pcm) in [
        ("-fkiln-bmi-image", "blank.pcm"),
        ("-fno-kiln-bmi-image", "p.pcm"),
        ("-fno-kiln-bmi-image", "k1.pcm"),
    ] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        ok(&d, &[flag, "-fmodule-file=imgp=m.pcm", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
    }
    let vt = vtable_lines(&irs[0]);
    assert_eq!(vt, vtable_lines(&irs[2]), "vtables and RTTI differ from a kind-1 import");
    // The key function is in the unit: the vtable is the unit's; an
    // importer's own class gets a vague-linkage one.
    assert!(vt.iter().any(|l| l.starts_with("@_ZTVN2ipW4imgp6AnimalE = external ")), "{vt:#?}");
    assert!(vt.iter().any(|l| l.starts_with("@_ZTV5Puppy = linkonce_odr ")), "{vt:#?}");
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");
    assert!(irs[0] == irs[2], "IR differs between the image and a kind-1 import");
}

const IMGU: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-using.cppm");
const IMGU_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-using-run.cpp");
const IMGU_HIDDEN: &str =
    include_str!("../../../tests/conformance/module.interface/image-using-hidden.cpp");

/// Stage S6 (§11.11 "Imports, partitions and using-declarations",
/// WP-1068): using-declarations, a using-enum-declaration, namespace
/// aliases and a using-directive come from the image. With the unit's
/// source blanked the importer still finds names through them (and ADL
/// through a class they name), runs, emits the replay's IR, and a
/// non-exported using-declaration stays invisible.
#[test]
fn kind2_declaration_image_using() {
    let d = scratch("image-using");
    std::fs::write(d.join("u.cppm"), IMGU).unwrap();
    std::fs::write(d.join("r.cpp"), IMGU_RUN).unwrap();
    std::fs::write(d.join("h.cpp"), IMGU_HIDDEN).unwrap();
    let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "u.cppm", "-o", "u.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    ok(&d, &["-c", "u.pcm", "-o", "u.o"]);
    blank_source(&d, "u.pcm", "blank.pcm");

    let notes = image_notes(&d, &["-fmodule-file=imgu=blank.pcm", "r.cpp", "u.o", "-o", "r"]);
    assert_eq!(notes, ["note: imported 'imgu' from its declaration image"]);
    let out = Command::new(d.join("r")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3 11 2 2 11 | 5 16 42 9\n");

    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "u.pcm")] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        ok(&d, &[flag, "-fmodule-file=imgu=m.pcm", "-S", "-emit-llvm", "r.cpp", "-o", "r.ll"]);
        irs.push(std::fs::read_to_string(d.join("r.ll")).unwrap());
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    // The same three errors, built from the image or replayed.
    let mut errs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "u.pcm")] {
        let o = kiln(&d, &[flag, &format!("-fmodule-file=imgu={pcm}"), "-fsyntax-only", "h.cpp"]);
        assert_ne!(o.code, 0, "{}", o.stderr);
        let e: Vec<String> = o
            .stderr
            .lines()
            .filter(|l| l.contains("error: "))
            .map(|l| l[l.find("h.cpp").unwrap_or(0)..].to_owned())
            .collect();
        errs.push(e);
    }
    assert_eq!(errs[0].len(), 3, "{:#?}", errs[0]);
    assert_eq!(errs[0], errs[1]);
}

const IMGP_A: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-part-a.cppm");
const IMGP_B: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-part-b.cppm");
const IMGPART: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-part.cppm");
const IMGP_IMPL: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-part-impl.cpp");
const IMGR: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-part-reexp.cppm");
const IMGPART_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-part-run.cpp");
const IMGP_HIDDEN: &str =
    include_str!("../../../tests/conformance/module.interface/image-part-hidden.cpp");

/// Stage S6 (§11.11 "Imports, partitions and using-declarations",
/// WP-1068): interface and implementation partitions, a primary that
/// re-exports one and imports the other, and a module that imports one
/// module and re-exports another all carry an image after a replayed
/// preamble. With everything after each preamble blanked, the consumer
/// and an implementation unit build, the program runs, the IR is the
/// replay's and the visibility errors are the same. A preamble ending in
/// an open conditional replays the rest of its unit.
#[test]
#[allow(clippy::too_many_lines)] // one module project, built both ways
fn kind2_declaration_image_imports() {
    let d = scratch("image-imports");
    let units = [
        ("imgu", "u.cppm", IMGU),
        ("imgp:a", "pa.cppm", IMGP_A),
        ("imgp:b", "pb.cppm", IMGP_B),
        ("imgp", "p.cppm", IMGPART),
        ("imgr", "r.cppm", IMGR),
    ];
    std::fs::write(d.join("impl.cpp"), IMGP_IMPL).unwrap();
    std::fs::write(d.join("run.cpp"), IMGPART_RUN).unwrap();
    std::fs::write(d.join("h.cpp"), IMGP_HIDDEN).unwrap();
    let mut mf: Vec<String> = Vec::new();
    let mut blank: Vec<String> = Vec::new();
    for (i, (name, src, text)) in units.iter().enumerate() {
        std::fs::write(d.join(src), text).unwrap();
        let pcm = format!("m{i}.pcm");
        let mut args: Vec<&str> = vec!["-v", "-fkiln-bmi-image"];
        args.extend(mf.iter().map(String::as_str));
        args.extend(["--precompile", src, "-o", &pcm]);
        let o = kiln(&d, &args);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(o.stderr.contains("with a declaration image of "), "{name}: {}", o.stderr);
        let mut args: Vec<&str> = mf.iter().map(String::as_str).collect();
        let obj = format!("m{i}.o");
        args.extend(["-c", &pcm, "-o", &obj]);
        ok(&d, &args);
        let b = format!("b{i}.pcm");
        if i == 0 {
            blank_source(&d, &pcm, &b);
        } else {
            blank_after_preamble(&d, &pcm, &b);
        }
        mf.push(format!("-fmodule-file={name}={pcm}"));
        blank.push(format!("-fmodule-file={name}={b}"));
    }
    let objs = ["m0.o", "m1.o", "m2.o", "m3.o", "m4.o"];

    let mut args: Vec<&str> = blank.iter().map(String::as_str).collect();
    args.extend(["-c", "impl.cpp", "-o", "impl.o"]);
    let notes = image_notes(&d, &args);
    assert_eq!(notes.len(), 3, "{notes:#?}");
    assert!(notes.iter().all(|n| n.ends_with("from its declaration image")), "{notes:#?}");
    let mut args: Vec<&str> = blank.iter().map(String::as_str).collect();
    args.extend(["run.cpp", "impl.o", "-o", "run"]);
    args.extend(objs);
    let notes = image_notes(&d, &args);
    assert_eq!(notes.len(), 5, "{notes:#?}");
    assert!(notes.iter().all(|n| n.ends_with("from its declaration image")), "{notes:#?}");
    let out = Command::new(d.join("run")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "25 42 9 7 14\n");

    let mut irs = Vec::new();
    for (flag, m) in [("-fkiln-bmi-image", &blank), ("-fno-kiln-bmi-image", &mf)] {
        let mut args: Vec<&str> = vec![flag];
        args.extend(m.iter().map(String::as_str));
        args.extend(["-S", "-emit-llvm", "run.cpp", "-o", "run.ll"]);
        ok(&d, &args);
        irs.push(std::fs::read_to_string(d.join("run.ll")).unwrap());
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    let mut errs = Vec::new();
    for (flag, m) in [("-fkiln-bmi-image", &blank), ("-fno-kiln-bmi-image", &mf)] {
        let mut args: Vec<&str> = vec![flag];
        args.extend(m.iter().map(String::as_str));
        args.extend(["-fsyntax-only", "h.cpp"]);
        let o = kiln(&d, &args);
        assert_ne!(o.code, 0, "{}", o.stderr);
        let e: Vec<String> = o
            .stderr
            .lines()
            .filter(|l| l.contains("error: "))
            .map(|l| l[l.find("h.cpp").unwrap_or(0)..].to_owned())
            .collect();
        errs.push(e);
    }
    assert_eq!(errs[0].len(), 3, "{:#?}", errs[0]);
    assert_eq!(errs[0], errs[1]);

    // The stop inside an open `#if`: the rest of the unit is replayed.
    std::fs::write(
        d.join("c.cppm"),
        "export module imgc;\n#if 1\nimport imgp;\n#endif\nexport constexpr int cv() { return 3; }\n",
    )
    .unwrap();
    let mut args: Vec<&str> = vec!["-v", "-fkiln-bmi-image"];
    args.extend(mf[1..4].iter().map(String::as_str));
    args.extend(["--precompile", "c.cppm", "-o", "c.pcm"]);
    let o = kiln(&d, &args);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    std::fs::write(d.join("cu.cpp"), "import imgc;\nstatic_assert(cv() == 3);\n").unwrap();
    let mut args: Vec<&str> = mf[1..4].iter().map(String::as_str).collect();
    args.extend(["-fmodule-file=imgc=c.pcm", "-fsyntax-only", "cu.cpp"]);
    let notes = image_notes(&d, &args);
    assert!(
        notes.contains(&"note: replayed 'imgc': its preamble ends in a conditional".to_owned()),
        "{notes:#?}"
    );

    // What refers to an imported declaration, and an import in an
    // included file, still fall back.
    std::fs::write(d.join("i.h"), "import imgp;\n").unwrap();
    for (src, why) in [
        (
            "export module f;\nimport imgp;\nexport inline int g() { return top::answer(); }\n",
            // WP-1360: the reasons name the kind of declaration.
            "a body referring to a declaration outside the image (a declaration of another unit)",
        ),
        (
            "export module f;\nimport imgp;\nexport int g(pa::Pt);\n",
            "a qualifier naming a namespace outside the image",
        ),
        (
            "export module f;\nimport imgp;\nexport struct D : top::Wrap {};\n",
            "a type declared outside the image (a declaration of another unit)",
        ),
        (
            "export module f;\nimport imgp;\nexport namespace q = pa;\n",
            "a using-directive or alias naming a namespace outside the image",
        ),
        (
            "export module f;\n#include \"i.h\"\nexport int g();\n",
            "an import outside the module's main file, or code after its `;`",
        ),
        (
            "export module f;\nimport imgp; export int g();\n",
            "an import outside the module's main file, or code after its `;`",
        ),
    ] {
        std::fs::write(d.join("f.cppm"), src).unwrap();
        let mut args: Vec<&str> = vec!["-v", "-fkiln-bmi-image"];
        args.extend(mf[1..4].iter().map(String::as_str));
        args.extend(["--precompile", "f.cppm", "-o", "f.pcm"]);
        let o = kiln(&d, &args);
        assert_eq!(o.code, 0, "{src}: {}", o.stderr);
        assert!(
            o.stderr.contains(&format!("(no declaration image: {why})")),
            "{src}: {}",
            o.stderr
        );
    }
    // A `//` comment after the `;` still leaves the preamble at a line
    // start ([cpp.module], [cpp.import]: the rest of the line is text).
    std::fs::write(d.join("f.cppm"), "export module f;\nimport imgp; // c\nexport int g();\n")
        .unwrap();
    let mut args: Vec<&str> = vec!["-v", "-fkiln-bmi-image"];
    args.extend(mf[1..4].iter().map(String::as_str));
    args.extend(["--precompile", "f.cppm", "-o", "f.pcm"]);
    let o = kiln(&d, &args);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
}

/// A unit with a node the image does not carry is written without one,
/// and `-v` names the first such node (§11.11 "Part 2a", "Fallback").
#[test]
#[allow(clippy::too_many_lines)] // a table of (unit, reason) cases
fn kind2_declaration_image_fallback() {
    let d = scratch("image-fallback");
    for (src, why) in [
        // WP-1350: lambdas and local classes are carried now
        // (image-lambda-forms-run.cpp), but not a lambda in a
        // requires-expression or a local class a deduced return type names.
        (
            "export module f;\nexport template <class T> concept C = requires { [] {}; };\n",
            "a closure or local class named before its context is recorded",
        ),
        // WP-1343: try blocks and delete-expressions are carried now
        // (image-body-forms-run.cpp). WP-1345: anonymous unions, implicit
        // members of specializations and dependent using-declarations are
        // carried now (image-decl-forms-run.cpp).
        (
            "export module f;\nexport inline auto g() { struct L { int v = 1; }; return L{}; }\n",
            "a closure or local class named before its context is recorded",
        ),
        (
            "export module f;\n#line 40 \"other.h\"\nexport constexpr int g() { return 1; }\n",
            "a file with #line directives or line markers",
        ),
        (
            "export module f;\ntemplate <class T> int h(T) { return 1; }\nexport template <class T> struct S { friend int h<>(S); };\nexport int k = h(S<int>{});\n",
            "a friend specialization or member of a class template",
        ),
        (
            "export module f;\nexport template <class T> struct B { T v; };\n\
             template <class T> struct B<T *> { T v; };\ntemplate struct B<int *>;\n",
            "an explicit instantiation of a partial specialization",
        ),
        (
            "export module f;\nexport template <template <class T> requires true class TT> struct W {};\n",
            "a template template parameter with a requires-clause",
        ),
        (
            "export module f;\nexport struct B { int f(); };\nexport struct S { friend int B::f(); };\n",
            "a friend member function",
        ),
        (
            "export module f;\nexport struct O {\n  template <class T> struct I { I(T) {} };\n  \
             template <class T> I(T*) -> I<T>;\n};\n",
            "a member deduction guide",
        ),
        (
            // WP-1344: one of a template with only its own constraints is
            // carried; WP-1358 carries a completed one with a constrained
            // member function, not one whose overloads differ in them.
            "export module f;\nexport template <class T> struct A {\n  \
             int f() requires (sizeof(T) > 1) { return 1; }\n  int f() const { return 2; }\n};\n\
             export inline int g() { return sizeof(A<long>); }\n",
            "a specialization of a constrained template: completed, with a constrained member",
        ),
        (
            "export module f;\nexport template <int N> struct F { int a : N; int b = 4; };\n\
             export inline int g() { F<3> x{}; x.a = 7; return x.a + x.b; }\n",
            "a specialization of a class template with a bit-field or a default member initializer",
        ),
        (
            // WP-5041: the lambda comes with the bodies, after the
            // importer completed `G<int>` (image_lambda_members).
            "export module f;\nexport template <class X> struct G {\n  \
             static constexpr auto lam = [](auto x) { return (int)x; };\n  \
             static constexpr int touch = 0;\n};\n\
             export inline int g() { return G<int>::touch; }\n",
            "a specialization of a class template with an instantiated static data member initializer the image carries in its bodies",
        ),
        // WP-1353: `using B::f;` in a class is carried now
        // (class_using_declarations_are_carried, pch_decls).
        (
            "export module f;\nexport struct B { B(int) {} };\nexport struct D : B { using B::B; };\n",
            "an inherited constructor or assignment operator",
        ),
        ("module;\nint h();\nexport module f;\nexport int g();\n", "a global module fragment"),
        // WP-1314: a defaulted `==` is carried now (image-defaulted-cmp-run.cpp).
    ] {
        std::fs::write(d.join("f.cppm"), src).unwrap();
        let o = kiln(&d, &["-v", "-fkiln-bmi-image", "--precompile", "f.cppm", "-o", "f.pcm"]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(
            o.stderr.contains("(no declaration image: ") && o.stderr.contains(why),
            "{src}: {}",
            o.stderr
        );
    }
}

/// The source capsule remains usable when its declaration image is older:
/// also the version 225 of a kiln that had the same layout and another
/// lookup for a template's defaulted comparison (WP-5557), 231, the last
/// version without definition-only routes (WP-5764), 238, the last one whose
/// key accounts lack the charge of a bare missing place (WP-5838), 262, the
/// last one without the candidates of a call (WP-5763), 263, whose keys lack
/// the place of a completion no type names (WP-5819), 277, the last one
/// without the qualifier of a destructor name (WP-5792), 283, the last one
/// whose `sizeof` and `alignof` records are a word shorter and whose stored
/// layouts of arrays and atomic types can be wrong (WP-5906), 284, whose
/// enumerators that name their own enumeration can have a wrong value
/// (WP-5944), 285, the last one without the class heads that
/// out-of-class member declarations repeat (WP-5691), 293, whose
/// `offsetof` can have rounded up the size of an array (WP-6345), and 294,
/// the last without the redeclaration links of WP-5751.
#[test]
fn kind2_older_image_replays_capsule() {
    use kiln_pp::bmi;
    let d = setup_im("older-image");
    ok(&d, &["-fkiln-bmi-image", "--precompile", "im.cppm", "-o", "im.pcm"]);
    let mut c = bmi::read(&std::fs::read(d.join("im.pcm")).unwrap()).unwrap();
    let version = kiln_sema::MODULE_IMAGE_VERSION;
    for older in [225, 231, 238, 242, 262, 263, 277, 283, 284, 285, 292, 293, 294, version - 1] {
        let image = c.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
        image.bytes[..4].copy_from_slice(&older.to_le_bytes());
        std::fs::write(d.join("older.pcm"), bmi::write(&c)).unwrap();
        let o = kiln(
            &d,
            &["-v", "-fkiln-bmi-image", "-fsyntax-only", "-fmodule-file=im=older.pcm", "u.cpp"],
        );
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(
            o.stderr.contains(&format!(
                "replayed 'im': its declaration image version is {older}, expected {version}"
            )),
            "{}",
            o.stderr
        );
    }
}

/// [basic.link]/8, WP-5751. An image of version 294 can hold a friend without
/// the earlier block-scope declaration of its function: the importer replays
/// the source, so the attributes of that declaration are kept. The old image
/// is the one of a module of the same length without the declaration, in the
/// module file of the program. Under the current version it is used and gives
/// the old answer, which shows that the version alone refuses it.
#[test]
fn kind2_image_with_older_redeclaration_chains_replays_capsule() {
    use kiln_pp::bmi;
    let version = kiln_sema::MODULE_IMAGE_VERSION;
    for (name, block, has) in [
        ("label", "int h(A) __asm__(\"lab\");", "@lab("),
        ("const", "__attribute__((const)) int h(A);", "memory(none)"),
        ("noreturn", "__attribute__((noreturn)) int h(A);", "noreturn"),
    ] {
        let d = scratch(&format!("image-old-chains-{name}"));
        std::fs::write(d.join("u.cpp"), "import m;\nint g() { return h(S()); }\n").unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let build = |body: &str, pcm: &str| {
                std::fs::write(
                    d.join("m.cppm"),
                    format!(
                        "export module m;\nexport struct A {{}};\nexport void f() {{ {body} }}\n\
                         export struct S : A {{ friend int h(A); }};\n"
                    ),
                )
                .unwrap();
                ok(&d, &[compat, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", pcm]);
                bmi::read(&std::fs::read(d.join(pcm)).unwrap()).unwrap()
            };
            let without = build(&" ".repeat(block.len()), "without.pcm");
            let image = without.section(bmi::SECTION_IMAGE).expect("an image").to_vec();
            let program = build(block, "m.pcm");
            // This kiln writes no image that could lose the link.
            assert!(program.section(bmi::SECTION_IMAGE).is_none(), "{name} {compat}");
            for written in [294, version] {
                let mut c = program.clone();
                let mut bytes = image.clone();
                bytes[..4].copy_from_slice(&written.to_le_bytes());
                c.sections.push(bmi::Section { tag: bmi::SECTION_IMAGE, bytes });
                c.sections.sort_by_key(|s| s.tag);
                std::fs::write(d.join("old.pcm"), bmi::write(&c)).unwrap();
                let args = [
                    compat,
                    "-v",
                    "-fkiln-bmi-image",
                    "-fmodule-file=m=old.pcm",
                    "-S",
                    "-emit-llvm",
                    "u.cpp",
                    "-o",
                    "u.ll",
                ];
                let o = kiln(&d, &args);
                assert_eq!(o.code, 0, "{}", o.stderr);
                let ir = std::fs::read_to_string(d.join("u.ll")).unwrap();
                let current = written == version;
                assert_eq!(
                    o.stderr.contains("imported 'm' from its declaration image"),
                    current,
                    "{name} {compat} {written}: {}",
                    o.stderr
                );
                assert_eq!(
                    o.stderr.contains(&format!(
                        "replayed 'm': its declaration image version is 294, expected {version}"
                    )),
                    !current,
                    "{name} {compat} {written}: {}",
                    o.stderr
                );
                assert_eq!(ir.contains(has), !current, "{name} {compat} {written}:\n{ir}");
            }
        }
    }
}

/// Images 225, 231 and 242 hold the source-location values of the start of a
/// macro invocation (WP-5556), and 260 and 273 hold `T{T{}}` as `T{}`
/// (WP-6087), and 276 the bound 1 of an array whose definition came late
/// (WP-5674), and 277 to 290 lack the targets of block-scope
/// using-declarations (WP-6501): they are replayed from the source capsule,
/// which gives today's. The numbers are written out, so the test fails if
/// `MODULE_IMAGE_VERSION` goes back to one of them.
#[test]
fn kind2_images_225_to_290_replay_capsule() {
    use kiln_pp::bmi;
    let d = setup_im("image-225-231-242");
    ok(&d, &["-fkiln-bmi-image", "--precompile", "im.cppm", "-o", "im.pcm"]);
    let mut c = bmi::read(&std::fs::read(d.join("im.pcm")).unwrap()).unwrap();
    let older = [225u32, 231, 242, 260, 273, 276, 277].into_iter().chain(283..=290);
    for older in older {
        let image = c.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
        image.bytes[..4].copy_from_slice(&older.to_le_bytes());
        std::fs::write(d.join("older.pcm"), bmi::write(&c)).unwrap();
        let args =
            ["-v", "-fkiln-bmi-image", "-fsyntax-only", "-fmodule-file=im=older.pcm", "u.cpp"];
        let o = kiln(&d, &args);
        assert_eq!(o.code, 0, "{}", o.stderr);
        let want = format!("replayed 'im': its declaration image version is {older}, expected ");
        assert!(o.stderr.contains(&want), "{}", o.stderr);
    }
}

/// WP-5674: files of an earlier build hold the bound 1 for `M::a<int>`, as
/// constants (section versions 10, 12 and 28) and in the declaration image
/// (versions 225, 231 and 276). All are refused and the source is read again.
/// The source in the file is changed to another bound, so each answer shows
/// where it is from.
#[test]
fn old_late_bounds_are_recomputed() {
    use kiln_pp::bmi;
    let d = scratch("old-late-bounds");
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\n\
         export struct M { template<class T> static T a[]; };\n\
         export inline int early() { return M::a<int>[0]; }\n\
         template<class T> T M::a[3] = {1};\n\
         export inline constexpr int bound = sizeof(M::a<int>) / sizeof(int);\n\
         export struct Holds { int f[sizeof(M::a<int>) / sizeof(int)]; };\n",
    )
    .unwrap();
    for (n, source) in [
        ("constant.cpp", "import m;\nint x[bound];\nstatic_assert(sizeof x == N * sizeof(int));\n"),
        ("type.cpp", "import m;\nstatic_assert(sizeof(Holds) == N * sizeof(int));\n"),
    ] {
        std::fs::write(d.join(n), source).unwrap();
    }
    ok(&d, &["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    let mut capsule = bmi::read_file(&d.join("m.pcm")).unwrap();
    let source = capsule.files.iter_mut().find(|f| f.path == "m.cppm").unwrap();
    source.text = source.text.replace("M::a[3]", "M::a[4]");
    let read = |flags: &[&str], n: &str, unit: &str| {
        let base = ["-v", "-fsyntax-only", "-fmodule-file=m=m.pcm"];
        let o = kiln(&d, &[&base[..], flags, &[n, unit]].concat());
        assert_eq!(o.code, 0, "{flags:?} {n} {unit}: {}", o.stderr);
        o.stderr
    };
    let image = &["-fkiln-bmi-image"][..];
    // This build's file: the stored constant and the image are used.
    std::fs::write(d.join("m.pcm"), bmi::write(&capsule)).unwrap();
    read(&[], "-DN=3", "constant.cpp");
    let used = read(image, "-DN=3", "type.cpp");
    assert!(used.contains("imported 'm' from its declaration image"), "{used}");
    for (constants, declarations) in [(10u32, 225u32), (12, 231), (28, 276)] {
        for (tag, at, version) in
            [(bmi::SECTION_CONSTS, 4, constants), (bmi::SECTION_IMAGE, 0, declarations)]
        {
            let section = capsule.sections.iter_mut().find(|s| s.tag == tag).unwrap();
            section.bytes[at..at + 4].copy_from_slice(&version.to_le_bytes());
        }
        std::fs::write(d.join("m.pcm"), bmi::write(&capsule)).unwrap();
        read(&[], "-DN=4", "constant.cpp");
        for unit in ["constant.cpp", "type.cpp"] {
            let replayed = read(image, "-DN=4", unit);
            let why =
                format!("replayed 'm': its declaration image version is {declarations}, expected ");
            assert!(replayed.contains(&why), "{replayed}");
        }
    }
}

/// Writes the module file `from` again as `to`, as another build of kiln
/// would have written it: only the stored build identity differs.
fn as_another_build(d: &Path, from: &str, to: &str) {
    use kiln_pp::bmi;
    let mut c = bmi::read(&std::fs::read(d.join(from)).unwrap()).unwrap();
    assert_eq!(Some(c.build.as_str()), kiln_driver::version::build_id(), "{from}");
    c.build = "0".repeat(32);
    std::fs::write(d.join(to), bmi::write(&c)).unwrap();
}

/// WP-5749: a module file another build of kiln wrote is refused whichever
/// way it is found, with the compiler at the same path: named, on a
/// prebuilt path, through the path another module file recorded, as a
/// header unit and as the input; with a declaration image and with carried
/// constants only.
#[test]
fn module_file_of_another_build_is_refused() {
    let d = scratch("another-build");
    let write = |n: &str, s: &str| std::fs::write(d.join(n), s).unwrap();
    write("a.cppm", "export module a;\nexport inline constexpr int k = 7;\n");
    write("b.cppm", "export module b;\nexport import a;\nexport constexpr int j = k + 1;\n");
    write("hu.h", "inline constexpr int h = 5;\n");
    write("ua.cpp", "import a;\nstatic_assert(k == 7);\n");
    write("ub.cpp", "import b;\nstatic_assert(k + j == 15);\n");
    write("uh.cpp", "import \"hu.h\";\nstatic_assert(h == 5);\n");
    std::fs::create_dir(d.join("pre")).unwrap();
    let mine = kiln_driver::version::build_id().expect("a test build knows its sources");
    let refused = |args: &[&str], file: &str| {
        let o = kiln(&d, args);
        assert_eq!(o.code, 1, "{args:?}: {}", o.stderr);
        let want = format!(
            "fatal error: module file '{file}' was written by another build of kiln ({}); \
             this is build {mine}: build the module file again\n",
            "0".repeat(32)
        );
        assert!(o.stderr.contains(&want), "{args:?}: {}", o.stderr);
        assert_eq!(o.stderr.matches("error: ").count(), 1, "{args:?}: {}", o.stderr);
    };
    for flags in [&["-fkiln-bmi-image"][..], &[]] {
        let run = |rest: &[&str]| ok(&d, &[flags, rest].concat());
        let with = |rest: &[&'static str]| [flags, rest].concat();
        run(&["--precompile", "a.cppm", "-o", "a.pcm"]);
        run(&["--precompile", "-fmodule-file=a=a.pcm", "b.cppm", "-o", "b.pcm"]);
        run(&["-fmodule-header", "hu.h", "-o", "hu.pcm"]);
        let named = with(&["-fsyntax-only", "-fmodule-file=a=a.pcm", "ua.cpp"]);
        let through = with(&["-fsyntax-only", "-fmodule-file=b=b.pcm", "ub.cpp"]);
        let prebuilt = with(&["-fsyntax-only", "-fprebuilt-module-path=pre", "ua.cpp"]);
        let header = with(&["-fsyntax-only", "-fmodule-file=hu.pcm", "uh.cpp"]);
        let input = with(&["-S", "-emit-llvm", "-o", "-", "a.pcm"]);
        std::fs::copy(d.join("a.pcm"), d.join("pre/a.pcm")).unwrap();
        for args in [&named, &through, &prebuilt, &header, &input] {
            ok(&d, args);
        }
        as_another_build(&d, "a.pcm", "a.pcm");
        as_another_build(&d, "hu.pcm", "hu.pcm");
        as_another_build(&d, "pre/a.pcm", "pre/a.pcm");
        refused(&named, "a.pcm");
        refused(&through, "a.pcm");
        refused(&prebuilt, "pre/a.pcm");
        refused(&header, "hu.pcm");
        refused(&input, "a.pcm");
    }
}

/// WP-5824 over WP-5749: a reader takes no written-reference certificate over
/// a module file of another build. Six aliases over variables whose
/// initializers run a body that reads an exception specification, three of
/// them the module's own where the file has no declaration image: charged
/// with this build's file, from its image and from its text; with another
/// build's file the import is refused, and no key is printed.
#[test]
fn certificates_over_a_module_file_of_another_build() {
    let d = scratch("another-build-certificates");
    let write = |n: &str, s: &str| std::fs::write(d.join(n), s).unwrap();
    let module = "export module m;
export struct X { X(); };
export template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
export template <int N> struct I { static constexpr int n = N; };
export constexpr int fx() { return noexcept(Cl<long>()) ? 1 : 2; }
export template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
export struct A { constexpr operator int() const { return fx(); } };
export struct B { constexpr operator int() const { return wv<Cl<long>>; } };
export template <class T> constexpr T va = A();
export template <class T> constexpr T vb = B();
export inline constexpr int sum = va<int> + vb<int>;
";
    // An alias naming such a variable keeps a module out of an image.
    let aliases = |export: &str, names: [&str; 3]| -> String {
        let one = |(v, n)| {
            format!(
                "{export}template <class T> using {n} = I<{v}>;\n{export}using {n}i = {n}<int>;\n"
            )
        };
        ["va<T>", "vb<T>", "vc<T>"].iter().zip(names).map(one).collect::<Vec<_>>().concat()
    };
    let run = |args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(["-std=c++20", "-fkiln-written-ref-keys"])
            .args(args)
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (o.status.code(), text(&o.stdout), text(&o.stderr))
    };
    let vc = "template <class T> constexpr int vc = va<int>;\n";
    let array = "int a[sum];\nstatic_assert(sizeof(a) == 4 * sizeof(int));\n";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for image in [true, false] {
            let own = aliases("export ", ["RA", "RB", "RC"]);
            let new = aliases("", ["UA", "UB", "UC"]);
            let again = "using r1 = RA<int>;\nusing r2 = RB<int>;\nusing r3 = RC<int>;\n";
            if image {
                let own = aliases("", ["RA", "RB", "RC"]);
                write("m.cppm", module);
                write("u.cpp", &format!("import m;\n{vc}{own}{new}{array}"));
            } else {
                write("m.cppm", &format!("{module}export {vc}{own}"));
                write("u.cpp", &format!("import m;\n{again}{new}{array}"));
            }
            let mut flags = vec![level, "-v"];
            flags.extend(image.then_some("-fkiln-bmi-image"));
            let with = |rest: &[&'static str]| [&flags[..], rest].concat();
            let (code, _, err) = run(&with(&["--precompile", "m.cppm", "-o", "m.pcm"]));
            assert_eq!(code, Some(0), "{level}: {err}");
            let read = with(&[
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-fmodule-file=m=m.pcm",
                "u.cpp",
            ]);
            let (code, out, err) = run(&read);
            assert_eq!(code, Some(0), "{level}: {err}");
            let used = err.contains("imported 'm' from its declaration image");
            assert_eq!(used, image, "{level}: {err}");
            for name in ["RA", "RB", "RC", "UA", "UB", "UC"] {
                let key = format!("keys  key=alias:{name}@");
                let certs: Vec<&str> = out
                    .lines()
                    .filter(|l| l.starts_with(&key))
                    .filter_map(|l| Some(l.split_once(" cert=")?.1))
                    .collect();
                assert_eq!(certs, ["0"], "{level} image={image} {name}: {out}");
            }

            as_another_build(&d, "m.pcm", "m.pcm");
            let (code, out, err) = run(&read);
            assert_eq!(code, Some(1), "{level}: {err}");
            let refusal = "fatal error: module file 'm.pcm' was written by another build of kiln";
            assert!(err.contains(refusal), "{level}: {err}");
            assert!(!out.contains("cert="), "{level}: {out}");
        }
    }
}

/// WP-5599 and WP-5749. A build that did not instantiate the call in the
/// narrowing check exported the fallback's value. Do not combine that
/// constant with an overload selected by this build in the importer.
#[test]
fn old_braced_constant_signature_is_refused() {
    let d = scratch("old-braced-constant-signature");
    let src = "export module m;
export template <int N> constexpr int f() { return N; }
export template <class T> constexpr auto g(int) -> decltype(char{f<sizeof(T)>()}, 1) { return 1; }
export template <class T> constexpr int g(long) { return 2; }
export inline constexpr int r = g<int>(0);
";
    std::fs::write(d.join("m.cppm"), src).unwrap();
    std::fs::write(d.join("u.cpp"), "import m;\nstatic_assert(r == 1 && g<int>(0) == 1);\n")
        .unwrap();
    for image in [false, true] {
        let mut flags = vec!["-std=c++20"];
        if image {
            flags.push("-fkiln-bmi-image");
        }
        let mut writer = flags.clone();
        writer.extend(["--precompile", "m.cppm", "-o", "m.pcm"]);
        ok(&d, &writer);
        flags.extend(["-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
        ok(&d, &flags);
        as_another_build(&d, "m.pcm", "m.pcm");
        let o = kiln(&d, &flags);
        assert_eq!(o.code, 1, "{}", o.stderr);
        assert!(o.stderr.contains("was written by another build of kiln"), "{}", o.stderr);
        assert_eq!(o.stderr.matches("error: ").count(), 1, "{}", o.stderr);
    }
}

/// [temp.deduct.call]/1, WP-5816. An older kiln dropped the template for an
/// argument that its trailing pack converts, so a constant it stored can be
/// the value another overload gives. Its file is refused (WP-5749); read by
/// the build that wrote it, the stored value is used as it is.
#[test]
fn old_non_deduced_pack_constant_is_refused() {
    use kiln_pp::bmi;

    let d = scratch("old-non-deduced-pack-constant");
    let now = "export module m;
export template <class...> struct List {};
export template <class T> struct Box { using type = int; };
export template <class... P>
constexpr int pick(List<P...>, typename Box<P>::type *...) { return 1; }
export constexpr int pick(...) { return 2; }
constexpr int not_ptr = 1;
export inline constexpr int k = pick(List<char>(), nullptr);
";
    // The same length, and the fallback is right.
    let fallback = now.replace("nullptr", "not_ptr");
    std::fs::write(d.join("m.cppm"), &fallback).unwrap();
    std::fs::write(d.join("u.cpp"), "import m;\nstatic_assert(k == 2);\n").unwrap();
    ok(&d, &["-std=c++20", "--precompile", "m.cppm", "-o", "m.pcm"]);
    let mut capsule = bmi::read(&std::fs::read(d.join("m.pcm")).unwrap()).unwrap();
    let source = capsule.files.iter_mut().find(|f| f.path == "m.cppm").unwrap();
    assert_eq!(source.text.len(), now.len());
    source.text = source.text.replace("(), not_ptr", "(), nullptr");
    std::fs::write(d.join("m.pcm"), bmi::write(&capsule)).unwrap();
    let args = &["-std=c++20", "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"];
    ok(&d, args);
    as_another_build(&d, "m.pcm", "m.pcm");
    let o = kiln(&d, args);
    assert_eq!(o.code, 1, "{}", o.stderr);
    assert!(o.stderr.contains("was written by another build of kiln"), "{}", o.stderr);
    assert_eq!(o.stderr.matches("error: ").count(), 1, "{}", o.stderr);
}

/// WP-5749: the data kiln reads when it runs can be another at every run
/// (`KILN_RESOURCE_DIR`, `-resource-dir`). A module file's text is read with
/// its writer's predefined macros, so a kiln whose data gives others
/// refuses it as another build's, with an image and without one, for every
/// kind of file. The same data in another directory is the same, options
/// that change macros are none of it, and another standard keeps its own
/// message.
#[test]
fn module_file_of_other_predefined_macros_is_refused() {
    let d = scratch("other-predefines");
    let write = |n: &str, s: &str| std::fs::write(d.join(n), s).unwrap();
    let target = "x86_64-unknown-linux-gnu";
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resource/predefines");
    for std in ["c++23", "c++26"] {
        let name = format!("{target}.{std}.txt");
        let text = std::fs::read_to_string(source.join(&name)).unwrap();
        let older =
            text.replace("__cpp_deleted_function 202403L", "__cpp_deleted_function 200000L");
        assert_ne!(older, text);
        for (dir, text) in [("new", &text), ("copy", &text), ("old", &older)] {
            std::fs::create_dir_all(d.join(dir).join("predefines")).unwrap();
            std::fs::write(d.join(dir).join("predefines").join(&name), text).unwrap();
        }
    }
    let value = "__cpp_deleted_function >= 202403L ? 1 : 0";
    write("m.cppm", &format!("export module m;\nexport constexpr int v = {value};\n"));
    write("h.h", &format!("inline constexpr int v = {value};\n"));
    for (name, v) in [("0", 0), ("1", 1)] {
        write(&format!("u{name}.cpp"), &format!("import m;\nstatic_assert(v == {v});\n"));
        write(&format!("h{name}.cpp"), &format!("import \"h.h\";\nstatic_assert(v == {v});\n"));
    }
    let target = format!("--target={target}");
    let run = |dir: &str, args: &[&str]| {
        let o = Command::new(kilnpp())
            .args(["-std=c++26", &target])
            .args(args)
            .env("KILN_RESOURCE_DIR", d.join(dir))
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    };
    let good = |dir: &str, args: &[&str]| {
        let o = run(dir, args);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{dir} {args:?}");
    };
    let mine = kiln_driver::version::build_id().expect("a test build knows its sources");
    let refused = |o: &Out, file: &str| {
        assert_eq!(o.code, 1, "{file}: {}", o.stderr);
        let start = format!(
            "fatal error: module file '{file}' was written by another build of kiln \
             ({mine}, predefined macros "
        );
        assert!(o.stderr.contains(&start), "{}", o.stderr);
        let this = format!("); this is build {mine}, predefined macros ");
        assert!(o.stderr.contains(&this), "{}", o.stderr);
        assert_eq!(o.stderr.matches("error: ").count(), 1, "{}", o.stderr);
    };
    for image in [&["-fkiln-bmi-image"][..], &[]] {
        let with = |rest: &[&str]| -> Vec<String> {
            image.iter().chain(rest).map(|&a| a.to_owned()).collect()
        };
        let build = |dir: &str| {
            let a = with(&["--precompile", "m.cppm", "-o", "m.pcm"]);
            good(dir, &a.iter().map(String::as_str).collect::<Vec<_>>());
            let a = with(&["-fmodule-header", "h.h", "-o", "h.pcm"]);
            good(dir, &a.iter().map(String::as_str).collect::<Vec<_>>());
            let pcm = std::fs::read(d.join("m.pcm")).unwrap();
            let c = kiln_pp::bmi::read(&pcm).unwrap();
            let held = c.sections.iter().any(|s| s.tag == kiln_pp::bmi::SECTION_IMAGE);
            assert_eq!(held, !image.is_empty());
        };
        for (writer, same, other, v) in [("old", "old", "new", "0"), ("new", "copy", "old", "1")] {
            build(writer);
            let (u, h) = (format!("u{v}.cpp"), format!("h{v}.cpp"));
            let named = with(&["-fsyntax-only", "-fmodule-file=m=m.pcm", &u]);
            let header = with(&["-fsyntax-only", "-fmodule-file=h.pcm", &h]);
            let input = with(&["-S", "-emit-llvm", "-o", "x.ll", "m.pcm"]);
            for (args, file) in [(&named, "m.pcm"), (&header, "h.pcm"), (&input, "m.pcm")] {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                good(same, &args);
                refused(&run(other, &args), file);
                // The option instead of the variable.
                refused(&run(same, &[&["-resource-dir", other], &args[..]].concat()), file);
            }
        }
        // The data is the same, the macros are not.
        build("new");
        for option in ["-O2", "-DX=1", "-U__cpp_deleted_function", "-ffast-math", "-mavx2"] {
            let quiet = "-Wno-builtin-macro-redefined";
            let a = with(&[option, quiet, "-fsyntax-only", "-fmodule-file=m=m.pcm", "u1.cpp"]);
            good("copy", &a.iter().map(String::as_str).collect::<Vec<_>>());
        }
        for dir in ["new", "old"] {
            let a = with(&["-std=c++23", "-fsyntax-only", "-fmodule-file=m=m.pcm", "u1.cpp"]);
            let o = run(dir, &a.iter().map(String::as_str).collect::<Vec<_>>());
            assert_eq!(o.code, 1, "{}", o.stderr);
            assert!(o.stderr.contains("built with '-std=c++26'"), "{}", o.stderr);
            assert!(!o.stderr.contains("another build"), "{}", o.stderr);
        }
    }
}

/// WP-5749: why another build's module file is refused, not replayed from
/// its text with its results dropped: the text is preprocessed with what
/// the writer recorded. An older value of a predefined macro and a lookup
/// the writer did not record both answer wrongly, without a message.
#[test]
fn the_text_of_another_builds_module_file_is_not_enough() {
    use kiln_pp::bmi;
    let d = scratch("another-build-text");
    let write = |n: &str, s: &str| std::fs::write(d.join(n), s).unwrap();
    write("opt.h", "\n");
    write(
        "m.cppm",
        "module;\n#if __has_include(\"opt.h\")\n#define HAS 1\n#else\n#define HAS 0\n#endif\n\
         export module m;\nexport constexpr int macro = __cpp_constexpr >= 202306L;\n\
         export constexpr int has = HAS;\n",
    );
    write("right.cpp", "import m;\nstatic_assert(macro == 1 && has == 1);\n");
    write("macro.cpp", "import m;\nstatic_assert(macro == 0 && has == 1);\n");
    write("lookup.cpp", "import m;\nstatic_assert(macro == 1 && has == 0);\n");
    ok(&d, &["-std=c++26", "--precompile", "m.cppm", "-o", "m.pcm"]);
    let mut c = bmi::read(&std::fs::read(d.join("m.pcm")).unwrap()).unwrap();
    // The text and the logs alone.
    c.sections.clear();
    let import = |c: &bmi::Capsule, main: &str| {
        std::fs::write(d.join("m.pcm"), bmi::write(c)).unwrap();
        kiln(&d, &["-std=c++26", "-fsyntax-only", "-fmodule-file=m=m.pcm", main])
    };
    let mut older = c.clone();
    let at = older.predefines.find("#define __cpp_constexpr ").unwrap();
    let end = at + older.predefines[at..].find('\n').unwrap();
    older.predefines.replace_range(at..end, "#define __cpp_constexpr 201907L");
    let mut fewer = c.clone();
    fewer.includes.clear();
    for (c, main) in [(&c, "right.cpp"), (&older, "macro.cpp"), (&fewer, "lookup.cpp")] {
        let o = import(c, main);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{main}");
        let mut other = c.clone();
        other.build = "0123456789ab".to_owned();
        let o = import(&other, main);
        assert_eq!(o.code, 1, "{main}: {}", o.stderr);
        assert!(o.stderr.contains("written by another build of kiln"), "{main}: {}", o.stderr);
    }
}

/// WP-5997: a module as a kiln wrote it whose lookup in `S::f` stopped at the
/// linkage specification: `cv` and the image's `S::f` hold the call of
/// `g(int)`, the capsule's text says `g(1.5)`, which means `M::g`. The file
/// is built from `g(1  )`, so that no offset moves, and gets the constants
/// version of that kiln, 12.
fn setup_stopped_at_block(name: &str, compat: &str) -> scratch::ScratchDir {
    use kiln_pp::bmi;
    let d = scratch(name);
    let unit = "export module m;\n\
                export extern \"C++\" { struct S { static constexpr int f(); }; }\n\
                export constexpr int g(int) { return 1; }\n\
                namespace M { constexpr int g(double) { return 2; } }\n\
                using namespace M;\n\
                extern \"C++\" { constexpr int S::f() { return g(1  ); } }\n\
                export constexpr int cv = S::f();\n";
    std::fs::write(d.join("m.cppm"), unit).unwrap();
    ok(&d, &[compat, "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    let mut capsule = bmi::read_file(&d.join("m.pcm")).unwrap();
    let source = capsule.files.iter_mut().find(|f| f.path == "m.cppm").unwrap();
    source.text = source.text.replace("g(1  )", "g(1.5)");
    let constants = capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_CONSTS).unwrap();
    constants.bytes[4..8].copy_from_slice(&12_u32.to_le_bytes());
    std::fs::write(d.join("m.pcm"), bmi::write(&capsule)).unwrap();
    d
}

/// WP-5997: the importer that replays such a module, here one that names this
/// build, does not take the stored constant, 1: the constants version is above
/// 12, so `cv` is computed from the text again, like the body, and both are 2.
/// A module file that names another build is refused before that (WP-5749).
#[test]
fn lookup_past_a_block_recomputes_the_stored_constant_of_an_older_file() {
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let d = setup_stopped_at_block("stopped-at-block-replay", compat);
        std::fs::write(
            d.join("u.cpp"),
            "import m;\nstatic_assert(cv == 2);\nstatic_assert(S::f() == 2);\n",
        )
        .unwrap();
        ok(&d, &[compat, "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
    }
}

/// WP-5997: the declaration image of such a module (version 238 is the last
/// one) is refused and the module replayed.
#[test]
fn lookup_past_a_block_refuses_an_older_image() {
    use kiln_pp::bmi;
    let version = kiln_sema::MODULE_IMAGE_VERSION;
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let d = setup_stopped_at_block("stopped-at-block-image", compat);
        let mut c = bmi::read_file(&d.join("m.pcm")).unwrap();
        let image = c.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
        image.bytes[..4].copy_from_slice(&238_u32.to_le_bytes());
        std::fs::write(d.join("m.pcm"), bmi::write(&c)).unwrap();
        std::fs::write(d.join("u.cpp"), "import m;\nstatic_assert(S::f() == 2);\n").unwrap();
        let args =
            [compat, "-v", "-fkiln-bmi-image", "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"];
        let o = kiln(&d, &args);
        assert_eq!(o.code, 0, "{}", o.stderr);
        let why = format!("replayed 'm': its declaration image version is 238, expected {version}");
        assert!(o.stderr.contains(&why), "{}", o.stderr);
    }
}

/// WP-5560: an image of version 238 or before says nothing of the operands
/// of `^^`. It is refused, and the replayed unit has their entries.
#[test]
fn kind2_image_without_reflection_operands_is_refused() {
    use kiln_pp::bmi;
    let d = scratch("image-operands");
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nexport { int f(); extern int hf[sizeof(^^f)]; }\n",
    )
    .unwrap();
    std::fs::write(d.join("u.cpp"), "import m;\nint n = sizeof(hf);\n").unwrap();
    let flags = ["-std=c++26", "-freflection", "-fkiln-written-refs", "-fkiln-bmi-image"];
    let run = |rest: &[&str]| {
        let o = kiln(&d, &[&flags, rest].concat());
        assert_eq!(o.code, 0, "{}", o.stderr);
        o
    };
    run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
    let read = |file: &str| {
        let file = format!("-fmodule-file=m={file}");
        run(&["-v", "-fsyntax-only", "-fkiln-dump-written-refs", &file, "u.cpp"])
    };
    let row = "m.cppm:2:42-2:43  expr  'f' -> f@m.cppm:2:14 op=^^ ";
    let current = read("m.pcm");
    assert!(current.stderr.contains("imported 'm' from its declaration image"));
    assert!(current.stdout.contains(row), "{}", current.stdout);
    let c = bmi::read(&std::fs::read(d.join("m.pcm")).unwrap()).unwrap();
    for older in [225u32, 231, 238] {
        let mut c = c.clone();
        let image = c.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
        image.bytes[..4].copy_from_slice(&older.to_le_bytes());
        std::fs::write(d.join("older.pcm"), bmi::write(&c)).unwrap();
        let o = read("older.pcm");
        let why = format!("replayed 'm': its declaration image version is {older}, expected ");
        assert!(o.stderr.contains(&why), "{}", o.stderr);
        assert!(o.stdout.contains(row), "{}", o.stdout);
    }
}

/// A damaged image section behind a valid checksum is the corrupt-file
/// error (or, for a flip that still decodes, at worst a different
/// module), never a panic.
#[test]
fn kind2_damaged_image_is_diagnosed() {
    use kiln_pp::bmi;
    let d = setup_im("image-damaged");
    ok(&d, &["-fkiln-bmi-image", "--precompile", "im.cppm", "-o", "im.pcm"]);
    let capsule = bmi::read(&std::fs::read(d.join("im.pcm")).unwrap()).unwrap();
    let sec = capsule.section(bmi::SECTION_IMAGE).unwrap().to_vec();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    for i in 0..30 {
        let mut c = capsule.clone();
        let s = c.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let at = (seed % sec.len() as u64) as usize;
        match i % 3 {
            0 => s.bytes.truncate(at),
            1 => s.bytes[at] ^= 0xff,
            _ => s.bytes.push(0),
        }
        std::fs::write(d.join("bad.pcm"), bmi::write(&c)).unwrap();
        let o =
            kiln(&d, &["-fkiln-bmi-image", "-fsyntax-only", "-fmodule-file=im=bad.pcm", "u.cpp"]);
        assert!(o.code == 0 || o.code == 1, "damage {i}: {}", o.stderr);
        if i % 3 != 1 {
            assert!(
                o.stderr.contains("fatal error: ") && o.stderr.contains("declaration image"),
                "damage {i}: {}",
                o.stderr
            );
        }
    }
}

/// The header of the S7 tests: functions, classes and templates, some of
/// them made by macros, #included in the purview of `m` (HM).
const HH: &str = "#define DECL_FN(name, v) inline int name() { return v; }\n\
                  #define CALL_NOPE(o) o.nope()\n\
                  #define TWICE(x) ((x) + (x))\n\
                  namespace hh {\n\
                  inline int add(int a, int b) { return a + b; }\n\
                  struct P { int x; int get() const { return x; } };\n\
                  template <class T> T twice(T t) { return TWICE(t.w); }\n\
                  template <class T> struct Box { T v; void bad() { CALL_NOPE(v); } };\n\
                  DECL_FN(seven, 7)\n\
                  }\n";
const HM: &str = "export module m;\nexport {\n#include \"h.h\"\n}\n\
                  export constexpr int sq(int x) { return x * x; }\n";
/// Errors located in the header: two instantiations whose bodies are
/// ill-formed there (through macros), and a call with a note there.
const HUSE: &str = "import m;\nint main() {\n  hh::Box<int> b{1};\n  b.bad();\n\
                    return hh::add(1) + hh::twice(3) + hh::seven() + hh::P{4}.get() + sq(2);\n}\n";

fn setup_hm(name: &str) -> scratch::ScratchDir {
    let d = scratch(name);
    std::fs::write(d.join("h.h"), HH).unwrap();
    std::fs::write(d.join("m.cppm"), HM).unwrap();
    std::fs::write(d.join("u.cpp"), HUSE).unwrap();
    ok(&d, &["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"]);
    d
}

/// The failing compile of `u.cpp` against `m.pcm`, with `flag`.
fn header_errors(d: &Path, flag: &str) -> String {
    let o = kiln(d, &[flag, "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
    assert_eq!(o.code, 1, "{flag}: {}", o.stderr);
    o.stderr
}

/// Whether a `-v` compile of `u.cpp` built `m` from its image, and its
/// lines naming `h.h` or the import.
fn header_notes(d: &Path) -> (bool, Vec<String>) {
    let o = kiln(d, &["-v", "-fkiln-bmi-image", "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
    let notes: Vec<String> = o
        .stderr
        .lines()
        .filter(|l| l.starts_with("note: imported '") || l.starts_with("note: replayed '"))
        .chain(o.stderr.lines().filter(|l| l.starts_with("note: './h.h'")))
        .map(str::to_owned)
        .collect();
    (notes.iter().any(|l| l == "note: imported 'm' from its declaration image"), notes)
}

/// Stage S7 (§11.11 "File table", "Expansion records", WP-1070): a
/// purview that #includes a header is carried by the image, and a
/// diagnostic in an imported header declaration shows the same caret,
/// include stack, macro notes and instantiation notes as after a replay.
#[test]
fn kind2_image_header_locations() {
    let d = setup_hm("image-header");
    let (image, notes) = header_notes(&d);
    assert!(image, "{notes:?}");
    let img = header_errors(&d, "-fkiln-bmi-image");
    for want in [
        "./h.h:5:12: note: 'add' declared here\n    5 | inline int add(int a, int b) { return a + b; }\n      |            ^\n",
        "./h.h:8:51: error: member reference base type 'int' is not a structure or union\n    8 | template <class T> struct Box { T v; void bad() { CALL_NOPE(v); } };\n      |                                                   ^\n",
        "./h.h:2:23: note: expanded from macro 'CALL_NOPE'\n    2 | #define CALL_NOPE(o) o.nope()\n      |                       ^\n",
        "u.cpp:4:5: note: in instantiation of member function 'hh::Box<int>::bad' requested here",
        "In file included from m.cppm:3:\n./h.h:7:49: error: member reference base type 'int' is not a structure or union",
    ] {
        assert!(img.contains(want), "{want}\n{img}");
    }
    assert_eq!(img, header_errors(&d, "-fno-kiln-bmi-image"), "image and replay agree");
}

/// A header edited after its module file was built never gives a wrong
/// caret: with the same size the image is used and the module file's
/// recorded text is shown (with a `-v` note); with another size, or
/// missing, the unit replays from its recorded text, with the reason.
#[test]
fn kind2_image_edited_header() {
    let d = setup_hm("image-edited-header");
    let before = header_errors(&d, "-fno-kiln-bmi-image");
    std::fs::write(d.join("h.h"), HH.replace("nope()", "nopf()")).unwrap();
    let (image, notes) = header_notes(&d);
    assert!(image, "{notes:?}");
    assert!(
        notes.iter().any(|l| l
            == "note: './h.h' changed since its module file was built; its recorded text is shown"),
        "{notes:?}"
    );
    assert_eq!(header_errors(&d, "-fkiln-bmi-image"), before, "same size: the recorded text");
    // Without a diagnostic in it, the header's text is never read.
    std::fs::write(d.join("ok.cpp"), "import m;\nint main() { return hh::add(1, 2) - 3; }\n")
        .unwrap();
    let o =
        kiln(&d, &["-v", "-fkiln-bmi-image", "-fsyntax-only", "-fmodule-file=m=m.pcm", "ok.cpp"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stderr.contains("note: imported 'm' from its declaration image")
            && !o.stderr.contains("changed since"),
        "{}",
        o.stderr
    );
    for (edit, why) in [
        (
            Some(format!("{HH}// one more line\n")),
            "'./h.h' changed since the module file was built",
        ),
        (None, "'./h.h' is missing"),
    ] {
        match &edit {
            Some(t) => std::fs::write(d.join("h.h"), t).unwrap(),
            None => std::fs::remove_file(d.join("h.h")).unwrap(),
        }
        let (image, notes) = header_notes(&d);
        assert!(
            !image && notes.iter().any(|l| l.starts_with("note: replayed 'm'") && l.contains(why)),
            "{notes:?}"
        );
        assert_eq!(header_errors(&d, "-fkiln-bmi-image"), before, "{why}: the replay's carets");
    }
}

/// A default argument whose uses a dependent cast left (WP-5674) does not cost
/// the module its declaration image, and the importer makes these uses, through
/// the cast or directly.
#[test]
fn kind2_image_uses_left_by_a_dependent_cast() {
    let d = scratch("image-dependent-cast");
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\n\
         template<int N> int value() { return N; }\n\
         export struct W { int a; template<class X> W(X x, int y = value<5>()) : a(x + y) {} };\n\
         export template<class T> int cast() { return W(0 * (int)sizeof(T)).a; }\n",
    )
    .unwrap();
    std::fs::write(d.join("cast.cpp"), "import m;\nint main() { return cast<int>() - 5; }\n")
        .unwrap();
    std::fs::write(d.join("direct.cpp"), "import m;\nint main() { return W(0).a - 5; }\n").unwrap();
    let o = kiln(
        &d,
        &["-fkiln-bmi-image", "-fkiln-bmi-image-census", "--precompile", "m.cppm", "-o", "m.pcm"],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.stderr, "image census for 'm': 5 top-level declarations, 5 carried, 0 not\n");
    ok(&d, &["-c", "m.pcm", "-o", "m.o"]);
    for unit in ["cast", "direct"] {
        let src = format!("{unit}.cpp");
        ok(&d, &["-fmodule-file=m=m.pcm", &src, "m.o", "-o", unit]);
        let run = Command::new(d.join(unit)).status().unwrap();
        assert_eq!(run.code(), Some(0), "{unit}");
    }
}

/// `-fkiln-bmi-image-census` (§11.11 "Fallback census") counts the first
/// fallback reason of each top-level declaration, with an example, and
/// writes the same module file as without it.
#[test]
fn kind2_image_census() {
    let d = scratch("image-census");
    std::fs::write(
        d.join("c.cppm"),
        "export module c;\n\
         export inline int g() { struct L { int v; }; return L{1}.v; }\n\
         export inline auto h() { enum E { e = 2 }; return E{}; }\n\
         export inline auto k() { return [] { struct R { int q; }; return R{1}; }(); }\n\
         export constexpr int sq(int x) { return x * x; }\n\
         export struct S { int a; };\n",
    )
    .unwrap();
    std::fs::write(d.join("p.cpp"), "int main() {}\n").unwrap();
    ok(&d, &["-fkiln-bmi-image", "--precompile", "c.cppm", "-o", "c.pcm"]);
    let o = kiln(
        &d,
        &["-fkiln-bmi-image", "-fkiln-bmi-image-census", "--precompile", "c.cppm", "-o", "c2.pcm"],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    let lines: Vec<&str> = o.stderr.lines().collect();
    assert_eq!(
        lines,
        [
            "image census for 'c': 5 top-level declarations, 3 carried, 2 not",
            "      2  a closure or local class named before its context is recorded  (first: c.cppm:3:20)",
        ],
        "{}",
        o.stderr
    );
    let (a, b) =
        (std::fs::read(d.join("c.pcm")).unwrap(), std::fs::read(d.join("c2.pcm")).unwrap());
    assert!(a == b, "the census leaves the module file unchanged");
    let o = kiln(&d, &["-fkiln-bmi-image-census", "-fsyntax-only", "p.cpp"]);
    assert_eq!((o.code, o.stderr.as_str()), (0, "image census: not a module unit\n"));
}

const IMGC: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-constraints.cppm");
const IMGC_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-constraints-run.cpp");
const IMGC_ERR: &str =
    include_str!("../../../tests/conformance/module.interface/image-constraints-errors.cpp");
const IMGD: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-deptypes.cppm");
const IMGD_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-deptypes-run.cpp");
const IMGD_ERR: &str =
    include_str!("../../../tests/conformance/module.interface/image-deptypes-errors.cpp");

#[test]
fn native_partial_matching_keeps_the_producers_concept_result() {
    // WP-4650, [temp.spec.partial.match]. Loading the completed P<X> must
    // preserve the producer's choice before HasBar's definition is loaded.
    let module = r"export module chosen;
export {
namespace N { struct X {}; struct Y {}; }
template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> struct Tr { static constexpr bool value = HasBar<T>; };
template<bool> struct Bv {};
template<class T, class = Bv<true>> struct P { static constexpr bool value = false; };
template<class T> struct P<T, Bv<Tr<T>::value>> { static constexpr bool value = true; };
PROOF_DECLARATION
constexpr bool warmed = P<N::X>::value;
}
";
    let use_module = "import chosen;\nstatic_assert(warmed == EXPECTED);\n\
                      static_assert(P<N::X>::value == EXPECTED);\n\
                      static_assert(!P<N::Y>::value);\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for proof in [false, true] {
            let d = scratch("image-partial-concept-result");
            let bar = if proof { "namespace N { void bar(X); }" } else { "" };
            std::fs::write(d.join("m.cppm"), module.replace("PROOF_DECLARATION", bar)).unwrap();
            std::fs::write(d.join("u.cpp"), use_module.replace("EXPECTED", &proof.to_string()))
                .unwrap();
            for recording in [false, true] {
                let args = ["-std=c++20", compat, "-v"];
                let common = || args.into_iter().chain(recording.then_some("-fkiln-written-refs"));
                let pre = common()
                    .chain(["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"])
                    .collect::<Vec<_>>();
                let o = kiln(&d, &pre);
                assert_eq!(o.code, 0, "{compat} {proof} {recording}: {}", o.stderr);
                let has_image = o.stderr.contains("with a declaration image of ");
                if !recording {
                    assert!(has_image, "{compat} {proof}: {}", o.stderr);
                }
                let replay = common()
                    .chain([
                        "-fno-kiln-bmi-image",
                        "-fsyntax-only",
                        "-fmodule-file=chosen=m.pcm",
                        "u.cpp",
                    ])
                    .collect::<Vec<_>>();
                ok(&d, &replay);
                let image_file = if has_image {
                    blank_source(&d, "m.pcm", "blank.pcm");
                    "-fmodule-file=chosen=blank.pcm"
                } else {
                    "-fmodule-file=chosen=m.pcm"
                };
                let image = common()
                    .chain(["-fkiln-bmi-image", "-fsyntax-only", image_file, "u.cpp"])
                    .collect::<Vec<_>>();
                let o = kiln(&d, &image);
                assert_eq!(o.code, 0, "{compat} {proof} {recording}: {}", o.stderr);
                assert_eq!(
                    o.stderr.contains("imported 'chosen' from its declaration image"),
                    has_image,
                    "{}",
                    o.stderr
                );
            }
        }
    }
}

#[test]
fn native_partial_deduced_arguments_with_written_refs() {
    // [temp.spec.partial.match]. The member's alias needs the selected
    // partial's argument int, which differs from the primary's int*.
    let d = scratch("image-partial-args-with-refs");
    std::fs::write(
        d.join("m.cppm"),
        r"export module selected;
export {
template<class T> struct P { static constexpr int value = 1; };
template<class T> struct P<T*> { using Elem = T; static constexpr int value = sizeof(T); };
struct Complete { P<int*> field; };
}
",
    )
    .unwrap();
    std::fs::write(
        d.join("u.cpp"),
        "import selected;\n\
        static_assert(__is_same(decltype(Complete::field)::Elem, int));\n\
        static_assert(P<int*>::value == sizeof(int));\n",
    )
    .unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let common = ["-std=c++20", compat, "-v", "-fkiln-written-ref-keys", "-fkiln-bmi-image"];
        let args =
            common.into_iter().chain(["--precompile", "m.cppm", "-o", "m.pcm"]).collect::<Vec<_>>();
        let o = kiln(&d, &args);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
        blank_source(&d, "m.pcm", "blank.pcm");
        let args = common
            .into_iter()
            .chain(["-fsyntax-only", "-fmodule-file=selected=blank.pcm", "u.cpp"])
            .collect::<Vec<_>>();
        assert_eq!(
            image_notes(&d, &args),
            ["note: imported 'selected' from its declaration image"]
        );
    }
}

/// Builds module `name` from `src` with a declaration image, then checks
/// that with the unit's source blanked `run` still links and prints
/// `stdout`, that its IR is the replay's, and that `err`'s diagnostics
/// are the replay's; returns them.
fn image_round_trip(
    dir: &str,
    name: &str,
    src: &str,
    run: &str,
    err: &str,
    stdout: &str,
) -> (scratch::ScratchDir, String) {
    let d = scratch(dir);
    std::fs::write(d.join("m.cppm"), src).unwrap();
    std::fs::write(d.join("u.cpp"), run).unwrap();
    std::fs::write(d.join("err.cpp"), err).unwrap();
    let std = "-std=c++20";
    let o = kiln(&d, &[std, "-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "a.pcm"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stderr.contains("with a declaration image of "), "{}", o.stderr);
    ok(&d, &[std, "-c", "a.pcm", "-o", "a.o"]);
    blank_source(&d, "a.pcm", "blank.pcm");

    let mf = format!("-fmodule-file={name}=blank.pcm");
    let notes = image_notes(&d, &[std, &mf, "u.cpp", "a.o", "-o", "u"]);
    assert_eq!(notes, [format!("note: imported '{name}' from its declaration image")]);
    let out = Command::new(d.join("u")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), stdout);

    let mf = format!("-fmodule-file={name}=m.pcm");
    let mut irs = Vec::new();
    for (flag, pcm) in [("-fkiln-bmi-image", "blank.pcm"), ("-fno-kiln-bmi-image", "a.pcm")] {
        std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
        ok(&d, &[std, flag, &mf, "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
        irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
    }
    assert!(irs[0] == irs[1], "IR differs between the image and the replay");

    let mf = format!("-fmodule-file={name}=a.pcm");
    let mut errs = Vec::new();
    for flag in ["-fkiln-bmi-image", "-fno-kiln-bmi-image"] {
        let e = kiln(&d, &[std, flag, "-fsyntax-only", &mf, "err.cpp"]);
        assert_eq!(e.code, 1, "{}", e.stderr);
        errs.push(e.stderr);
    }
    assert_eq!(errs[0], errs[1], "diagnostics differ between the image and the replay");
    (d, errs.swap_remove(0))
}

/// WP-1284 (§11.11 "Constraints"): concepts, constrained templates and
/// requires-expressions come from the image. With the unit's source
/// blanked an importer still checks satisfaction and runs them, its IR
/// is the replay's, and an unsatisfied constraint is explained with the
/// replay's notes, in the module ([temp.constr.constr]).
#[test]
fn kind2_declaration_image_constraints() {
    let (_dir, errs) = image_round_trip(
        "image-cons",
        "imgc",
        IMGC,
        IMGC_RUN,
        IMGC_ERR,
        "1 2 3 4 2 5 6 7 1 17 0 0 8 1 1 1\n",
    );
    for want in [
        "m.cppm:6:11: note: because 'Three' does not satisfy 'Small'",
        "m.cppm:3:36: note: because 'sizeof(Three) <= 2' (3 <= 2) evaluated to false",
        "m.cppm:12:7: note: candidate function not viable: constraints not satisfied",
    ] {
        assert!(errs.contains(want), "{want}: {errs}");
    }
}

/// WP-1284 (§11.11 "Dependent types", "Deduction guides"): dependent
/// types and names, member pointers, vectors and class template argument
/// deduction (implicit guides re-formed, explicit ones carried) come from
/// the image. An error inside an instantiated pattern sits at the written
/// component of the dependent name, as after a replay ([temp.dep]).
#[test]
fn kind2_declaration_image_dependent_types() {
    let (_dir, errs) = image_round_trip(
        "image-dep",
        "imgd",
        IMGD,
        IMGD_RUN,
        IMGD_ERR,
        "0 1 5 3 4 5 6 1 7 5 | 7 1 3 8 1 5 8\n",
    );
    for want in [
        "m.cppm:15:51: error: no member named 'inner' in 'B'",
        "m.cppm:14:53: error: no member named 'value' in 'C'",
        "note: implicit deduction guide declared as 'template <class T> Wrap(T *p) -> id::Wrap<T>'",
    ] {
        assert!(errs.contains(want), "{want}: {errs}");
    }
}

const IMGPI: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-pattern-inits.cppm");
const IMGPI_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-pattern-inits-run.cpp");
const IMGPI_ERR: &str =
    include_str!("../../../tests/conformance/module.interface/image-pattern-inits-errors.cpp");

/// WP-1310 (§11.11 "Pattern mem-initializers"): the mem-initializers of
/// class template constructors, as parsed, and attributed locals come
/// from the image. With the unit's source blanked an importer still
/// instantiates them, its IR is the replay's, and a mem-initializer that
/// does not instantiate is diagnosed in the module, as after a replay
/// ([class.base.init], [temp.inst]/4).
#[test]
fn kind2_declaration_image_pattern_inits() {
    let (_dir, errs) = image_round_trip(
        "image-pi",
        "imgpi",
        IMGPI,
        IMGPI_RUN,
        IMGPI_ERR,
        "4 1 5 3 2 7 10 11 6 7\n",
    );
    for want in [
        "m.cppm:29:43: error: invalid operands to binary expression ('NC' and 'int')",
        "m.cppm:18:23: error: no matching conversion for functional-style cast from 'int' to 'NC'",
    ] {
        assert!(errs.contains(want), "{want}: {errs}");
    }
}

/// WP-1352 (§11.11 "Forms carried by WP-1352"): an explicit
/// specialization declared, then defined after a later template; a
/// partial specialization declared, then defined with a template-head of
/// its own; implicit variable template specializations. With the unit's
/// source blanked an importer runs them, its IR is the replay's, and a
/// redefinition points at the module's definition.
#[test]
fn kind2_declaration_image_wp1352_forms() {
    let src = "\
export module w;
export template <class T> struct tr;
template <> struct tr<char>;
export template <class T, int E> struct base { static constexpr int eof() { return E; } };
template <> struct tr<char> : base<char, -1> { static int twice(int x) { return 2 * x; } };
export template <class T> struct hs;
template <class T> struct hs<T *>;
template <class U> struct hs<U *> { static constexpr int n = sizeof(U); };
export template <class T> inline constexpr T e_v = T(2.5);
export inline constexpr double e = e_v<double>;
export template <class T> constexpr T sq_v = e_v<T> * e_v<T>;
export inline constexpr long sq = sq_v<long>;
export template <class T> T inc(T t) { return t; }
template <> int inc<int>(int t) { return t + 1; }
export template <class T> T dbl(T t) { return t + t; }
";
    let run = "\
import w;
#include <stdio.h>
int main() {
  printf(\"%d %d %d %g %ld %g %d %d %ld\\n\", tr<char>::twice(3), tr<char>::eof(), hs<int *>::n, e,
         sq, sq_v<double>, inc(4), dbl(5), dbl(6L));
}
";
    let err = "import w;\ntemplate <class U> struct hs<U *> {};\nint x = e_v<int> + nope;\n";
    let (_dir, errs) =
        image_round_trip("image-wp1352", "w", src, run, err, "6 -1 4 2.5 4 6.25 5 10 12\n");
    assert!(errs.contains("m.cppm:8:27: note: previous definition is here"), "{errs}");
}

/// The refusal of a variable template specialization of a placeholder
/// type (WP-5051).
const PLACEHOLDER: Option<&str> = Some("a variable template specialization of a placeholder type");
/// The refusal of a variable template specialization of a deduced class
/// type (WP-5051).
const DEDUCED_CLASS: Option<&str> =
    Some("a variable template specialization of a deduced class type");

/// WP-5051 (§11.11 "Forms carried by WP-1352"): each form of a variable
/// template specialization instantiated in the unit, as `(name, unit
/// body, importer, refusal)`; `None` is carried in the image. The
/// importer names the specialization too.
const VAR_SPEC_FORMS: &[(&str, &str, &str, Option<&str>)] = &[
    (
        "auto",
        "export template <class X> constexpr auto vk = sizeof(X) + 1;\n\
         export constexpr auto r = vk<int>;\n",
        "static_assert(r == sizeof(int) + 1 && vk<int> == 5);\n\
         int main() { return r == 5 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "auto in a body",
        "export template <class X> constexpr auto vk = sizeof(X) + 1;\n\
         export inline int f() { return vk<int>; }\n",
        "int main() { return f() == 5 && vk<int> == 5 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "auto, not constexpr",
        "export template <class X> auto vk = sizeof(X) + 1;\nexport auto r = vk<int>;\n",
        "int main() { return r == 5 && vk<int> == 5 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "auto, a dependent initializer",
        "export template <class X> constexpr auto vk = X{} + 1;\n\
         export constexpr auto r = vk<int>;\n",
        "static_assert(r == 1);\nint main() { return vk<int> == 1 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "auto&",
        "export int g0 = 4;\nexport template <class X> auto &vk = g0;\nexport int &r = vk<int>;\n",
        "int main() { return &r == &g0 && &vk<int> == &g0 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "const auto&",
        "export template <class X> constexpr int k = sizeof(X);\n\
         export template <class X> constexpr const auto &vk = k<X>;\n\
         export constexpr const int &r = vk<int>;\n",
        "static_assert(r == 4 && vk<int> == 4);\nint main() { return &vk<int> == &k<int> ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "const auto*",
        "export template <class X> constexpr int k = sizeof(X);\n\
         export template <class X> constexpr const auto *vk = &k<X>;\n\
         export constexpr const int *r = vk<int>;\n",
        "static_assert(*r == 4 && vk<int> == &k<int>);\nint main() { return *vk<int> == 4 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "decltype(auto)",
        "export template <class X> constexpr decltype(auto) vk = sizeof(X) + 2;\n\
         export constexpr auto r = vk<int>;\n",
        "static_assert(r == 6 && vk<int> == 6);\nint main() { return r == 6 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "constrained auto",
        "template <class T> concept Small = sizeof(T) <= 8;\n\
         export template <class X> constexpr Small auto vk = sizeof(X) + 3;\n\
         export constexpr auto r = vk<int>;\n",
        "static_assert(r == 7 && vk<int> == 7);\nint main() { return r == 7 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "a static data member template",
        "export struct S { template <class X> static constexpr auto m = sizeof(X) * 2; };\n\
         export constexpr auto r = S::m<int>;\n",
        "static_assert(r == 8 && S::m<int> == 8);\nint main() { return S::m<int> == 8 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "a static data member template, not constexpr",
        "export struct S { template <class X> static inline auto m = sizeof(X) * 2; };\n\
         export auto r = S::m<int>;\n",
        "int main() { return r == 8 && S::m<int> == 8 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "a static data member template of a class template",
        "export template <class T> struct C {\n\
           template <class X> static constexpr auto m = sizeof(X) + sizeof(T);\n\
         };\n\
         export constexpr auto r = C<char>::m<int>;\n",
        "static_assert(r == 5 && C<char>::m<int> == 5);\n\
         int main() { return C<char>::m<int> == 5 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "a deduced class type, a dependent initializer",
        "template <class T> struct W { T v; constexpr W(T x) : v(x) {} };\n\
         export template <class X> constexpr W vk = W(X{});\n\
         export constexpr auto r = vk<int>;\n",
        "static_assert(r.v == 0 && vk<int>.v == 0);\nint main() { return vk<int>.v; }\n",
        DEDUCED_CLASS,
    ),
    // Deduced by the pattern: a class type, as if written.
    (
        "a deduced class type, deduced by the pattern",
        "template <class T> struct W { T v; constexpr W(T x) : v(x) {} };\n\
         export template <class X> constexpr W vk = W(sizeof(X));\n\
         export constexpr auto r = vk<int>;\n",
        "static_assert(r.v == 4 && vk<int>.v == 4);\nint main() { return vk<int>.v == 4 ? 0 : 1; }\n",
        None,
    ),
    // The pattern selected decides: the image keeps the selection.
    (
        "a placeholder partial specialization, selected",
        "export template <class X> constexpr int pv = 1;\n\
         template <class X> constexpr auto pv<X *> = sizeof(X) + 10;\n\
         export constexpr auto r = pv<int *>;\n",
        "static_assert(r == 14 && pv<int *> == 14 && pv<int> == 1);\n\
         int main() { return pv<int *> == 14 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "a placeholder partial specialization, not selected",
        "export template <class X> constexpr int pv = 1;\n\
         template <class X> constexpr auto pv<X *> = sizeof(X) + 10;\n\
         export constexpr auto r = pv<int>;\n",
        "static_assert(r == 1 && pv<int *> == 14 && pv<int> == 1);\n\
         int main() { return pv<int> == 1 ? 0 : 1; }\n",
        None,
    ),
    (
        "a placeholder primary, a partial specialization selected",
        "export template <class X> constexpr auto qv = sizeof(X);\n\
         template <class X> constexpr int qv<X *> = 7;\n\
         export constexpr auto r = qv<int *>;\n",
        "static_assert(r == 7 && qv<int *> == 7 && qv<int> == 4);\n\
         int main() { return qv<int *> == 7 ? 0 : 1; }\n",
        None,
    ),
    (
        "a placeholder primary, selected over a partial specialization",
        "export template <class X> constexpr auto qv = sizeof(X);\n\
         template <class X> constexpr int qv<X *> = 7;\n\
         export constexpr auto r = qv<int>;\n",
        "static_assert(r == 4 && qv<int *> == 7 && qv<int> == 4);\n\
         int main() { return qv<int> == 4 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    // An explicit specialization is a declaration of its own, deduced as
    // any variable; an implicit one beside it is not.
    (
        "a placeholder explicit specialization",
        "export template <class X> constexpr auto ev = sizeof(X);\n\
         template <> constexpr auto ev<int> = 42;\n\
         export constexpr auto r = ev<int>;\n",
        "static_assert(r == 42 && ev<int> == 42 && ev<char> == 1);\n\
         int main() { return ev<int> == 42 ? 0 : 1; }\n",
        None,
    ),
    (
        "an implicit specialization beside an explicit one",
        "export template <class X> constexpr auto ev = sizeof(X);\n\
         template <> constexpr auto ev<int> = 42;\n\
         export constexpr auto r = ev<char>;\n",
        "static_assert(r == 1 && ev<int> == 42 && ev<char> == 1);\n\
         int main() { return ev<char> == 1 ? 0 : 1; }\n",
        PLACEHOLDER,
    ),
    (
        "a placeholder explicit specialization of a typed template",
        "export template <class X> constexpr int ei = 1;\n\
         template <> constexpr auto ei<int> = 2;\n\
         export constexpr auto r = ei<int>;\n",
        "static_assert(r == 2 && ei<int> == 2);\nint main() { return ei<int> == 2 ? 0 : 1; }\n",
        None,
    ),
    // Controls: no placeholder, carried.
    (
        "int",
        "export template <class X> constexpr int vi = sizeof(X);\n\
         export constexpr int r = vi<int>;\n",
        "static_assert(r == 4 && vi<int> == 4 && vi<char> == 1);\n\
         int main() { return vi<int> == 4 ? 0 : 1; }\n",
        None,
    ),
    (
        "int, not constexpr",
        "export template <class X> int vi = sizeof(X);\nexport int r = vi<int>;\n",
        "int main() { return r == 4 && vi<int> == 4 ? 0 : 1; }\n",
        None,
    ),
];

/// WP-5051 (§11.11 "Forms carried by WP-1352", [dcl.spec.auto.general]/11,
/// [dcl.type.class.deduct]): the importer deduces a variable template
/// specialization of placeholder type from its initializer while it
/// reads the records, before the bodies are in, so the image refuses
/// one: an importer replays the unit. Every other form is carried, its
/// source blanked. Either way, under both clang compatibility levels
/// and with and without written references, the importer's IR is the
/// replay's and both programs run.
#[test]
fn kind2_declaration_image_placeholder_var_specs() {
    fn with<'a>(compat: &'a str, refs: bool, rest: &[&'a str]) -> Vec<&'a str> {
        let mut v = vec![compat];
        v.extend(refs.then_some("-fkiln-written-refs"));
        v.extend_from_slice(rest);
        v
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for refs in [false, true] {
            for &(form, body, run, why) in VAR_SPEC_FORMS {
                let d = scratch("image-var-placeholder");
                std::fs::write(d.join("m.cppm"), format!("export module m;\n{body}")).unwrap();
                std::fs::write(d.join("u.cpp"), format!("import m;\n{run}")).unwrap();
                let at = format!("{form} {compat} refs={refs}");
                let pre = with(
                    compat,
                    refs,
                    &["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "a.pcm"],
                );
                let o = kiln(&d, &pre);
                assert_eq!(o.code, 0, "{at}: {}", o.stderr);
                match why {
                    Some(why) => assert!(
                        o.stderr.contains(&format!("(no declaration image: {why})")),
                        "{at}: {}",
                        o.stderr
                    ),
                    None => assert!(
                        o.stderr.contains("with a declaration image of "),
                        "{at}: {}",
                        o.stderr
                    ),
                }
                ok(&d, &with(compat, refs, &["-c", "a.pcm", "-o", "a.o"]));
                if why.is_none() {
                    blank_source(&d, "a.pcm", "blank.pcm");
                }
                let image = if why.is_none() { "blank.pcm" } else { "a.pcm" };
                let mut irs = Vec::new();
                for (flag, pcm) in [("-fkiln-bmi-image", image), ("-fno-kiln-bmi-image", "a.pcm")] {
                    std::fs::copy(d.join(pcm), d.join("m.pcm")).unwrap();
                    let o = kiln(
                        &d,
                        &with(
                            compat,
                            refs,
                            &[
                                "-v",
                                flag,
                                "-fmodule-file=m=m.pcm",
                                "-S",
                                "-emit-llvm",
                                "u.cpp",
                                "-o",
                                "u.ll",
                            ],
                        ),
                    );
                    assert_eq!(o.code, 0, "{at} {flag}: {}", o.stderr);
                    assert_eq!(
                        o.stderr.contains("note: imported 'm' from its declaration image"),
                        flag == "-fkiln-bmi-image" && why.is_none(),
                        "{at} {flag}: {}",
                        o.stderr
                    );
                    irs.push(std::fs::read_to_string(d.join("u.ll")).unwrap());
                    ok(
                        &d,
                        &with(
                            compat,
                            refs,
                            &[flag, "-fmodule-file=m=m.pcm", "u.cpp", "a.o", "-o", "u"],
                        ),
                    );
                    let st = Command::new(d.join("u")).status().unwrap();
                    assert!(st.success(), "{at} {flag}: the program exits with {st}");
                }
                assert!(irs[0] == irs[1], "{at}: IR differs between the image and the replay");
            }
        }
    }
}

/// WP-1353, spec/modules.md §11.11 "Forms carried by WP-1353": class
/// templates named through a qualifier in dependent types (an alias, a
/// base class, a concept, a member) and a deprecated explicit
/// instantiation declaration. With the unit's source blanked an importer
/// runs them, its IR is the replay's, and a constraint built through the
/// qualifier is still checked.
#[test]
fn kind2_declaration_image_wp1353_forms() {
    let src = "\
export module w;
struct no { static constexpr bool value = false; };
template <bool> struct pick;
template <> struct pick<true> {
  template <class R, class F, class... Rest>
  using result = typename pick<!bool(F::value) && sizeof...(Rest) != 0>::template result<F, Rest...>;
};
template <> struct pick<false> { template <class R, class...> using result = R; };
template <class... A> using any = typename pick<sizeof...(A) != 0>::template result<no, A...>;
template <class T> struct is_ptr { static constexpr bool value = false; };
template <class T> struct is_ptr<T *> { static constexpr bool value = true; };
export template <class T> struct ptr_or : any<is_ptr<T>, is_ptr<T *>> {};
export template <class T> concept ptrish = any<is_ptr<T>>::value;
struct holder { template <class T> struct box { T v; }; };
export template <class T> struct wrap { typename holder::template box<T> b; };
export template <class T> struct old { T v; int get() const { return int(v); } };
extern template struct __attribute__((__deprecated__)) old<char>;
";
    let run = "\
import w;
#include <stdio.h>
int main() {
  wrap<int> x{{3}};
  old<int> o{4};
  printf(\"%d %d %d %d\\n\", ptr_or<int>::value, ptrish<int *>, x.b.v, o.get());
}
";
    let err = "import w;\nstatic_assert(ptrish<int>);\n";
    let (_dir, errs) = image_round_trip("image-wp1353", "w", src, run, err, "1 1 3 4\n");
    assert!(errs.contains("static assertion failed"), "{errs}");
}

const IMGLF: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-lambda-forms.cppm");
const IMGLF_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-lambda-forms-run.cpp");
const IMGWF: &str =
    include_str!("../../../tests/conformance/module.interface/Inputs/img-wp1350-forms.cppm");
const IMGWF_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-wp1350-forms-run.cpp");
const IMGGL: &str = include_str!(
    "../../../tests/conformance/module.interface/Inputs/img-generic-lambda-templ.cppm"
);
const IMGGL_RUN: &str =
    include_str!("../../../tests/conformance/module.interface/image-generic-lambda-templ-run.cpp");

/// WP-1350 (§11.11 "Forms carried by WP-1350"): lambdas, closure types,
/// local classes and enumerations come from the image. With the unit's
/// source blanked an importer still runs them, its IR is the replay's,
/// and a closure's deleted copy assignment is diagnosed as after a
/// replay ([expr.prim.lambda.closure]).
#[test]
fn kind2_declaration_image_lambdas() {
    let err = "import imglf;\nint main() { lf::withcap = lf::withcap; }\n";
    let (_dir, errs) = image_round_trip("image-lf", "imglf", IMGLF, IMGLF_RUN, err, "");
    let want = "cannot be assigned because its copy assignment operator is implicitly deleted";
    assert!(errs.contains(want), "{errs}");
}

/// WP-4655: a qualified initializer's lexical lookup context must not
/// change the closure context carried by a declaration image.
#[test]
fn kind2_declaration_image_lambda_in_qualified_initializer() {
    let src = "\
export module m;
export struct C { static int s; };
int C::s = [] { return 13; }();
export int value() { return C::s; }
constexpr int pick(int) { return 41; }
namespace legacy {
  namespace fs { template<class U> constexpr int pick(U) { return 13; } }
  template<class T> struct D { static const int result; };
  template<class T> extern const int ns_result;
}
template<class T> const int legacy::D<T>::result = [] {
  using namespace fs;
  return pick(T{});
}();
template<class T> const int legacy::ns_result = [](auto q) {
  using namespace fs;
  return pick(q);
}(T{});
export template<class T> constexpr int probe() { return legacy::D<T>::result; }
export template<class T> constexpr int probe_ns() { return legacy::ns_result<T>; }
";
    let run = "\
import m;
extern \"C\" int printf(const char *, ...);
static_assert(probe<int>() == 41);
static_assert(probe<long>() == 13);
static_assert(probe_ns<int>() == 13);
static_assert(probe_ns<long>() == 13);
int main() { printf(\"%d\\n\", value()); }
";
    let err = "import m;\nstatic_assert(sizeof(C::s) == 0);\n";
    let (_, errs) =
        image_round_trip("image-qualified-initializer-lambda", "m", src, run, err, "13\n");
    assert!(errs.contains("static assertion failed"), "{errs}");
}

/// WP-4050: a carried call with a function-template default argument
/// instantiates the numbered closure from the pattern, as replay does.
#[test]
fn kind2_declaration_image_inline_default_lambda() {
    let src = "\
export module m;
using Callback = int (*)();
template<class T> constexpr Callback get_callback(T, Callback cb = [] { return 8; }) {
  return cb;
}
export inline constexpr Callback carried() { return get_callback(1); }
";
    let run = "\
import m;
extern \"C\" int printf(const char *, ...);
int main() { printf(\"%d\\n\", carried()()); }
";
    let err = "import m;\nstatic_assert(carried()() == 9);\n";
    let (dir, errs) = image_round_trip("image-inline-default-lambda", "m", src, run, err, "8\n");
    assert!(errs.contains("static assertion failed"), "{errs}");
    let ir = std::fs::read_to_string(dir.join("u.ll")).unwrap();
    let invoke = ir.lines().find(|l| {
        l.starts_with("define ") && l.contains("get_callback") && l.contains("__invokeEv")
    });
    assert!(invoke.is_some_and(|l| l.contains("linkonce_odr") && l.contains("UlvE_")), "{ir}");
}

/// WP-1350: designated initializers in templates, vectors of a dependent
/// count, a member typedef named in a member alias template and default
/// argument uses of a specialization's parameters come from the image; a
/// designator naming no member of the instantiated type is diagnosed in
/// the module, as after a replay ([dcl.init.aggr]).
#[test]
fn kind2_declaration_image_designators_and_spec_defaults() {
    let err = "import imgwf;\nstruct Z { int a; };\nint main() { return wf::dep(Z{1}).a; }\n";
    let (_dir, errs) = image_round_trip("image-wf", "imgwf", IMGWF, IMGWF_RUN, err, "");
    let want = "m.cppm:6:57: error: field designator 'e' does not refer to any field in type 'Z'";
    assert!(errs.contains(want), "{errs}");
}

/// WP-3410: generic lambdas in function templates, a class template's
/// members, nested ones, with a template parameter list or a constrained
/// placeholder, in a default argument and in a variable template's
/// initializer come from the image (the writer's own decode check used
/// to refuse their call operator templates' depth). With the unit's
/// source blanked an importer instantiates and runs them, its IR is the
/// replay's, and a closure called with an argument its constraint
/// rejects is diagnosed as after a replay ([expr.prim.lambda.closure]/3,
/// [temp.constr.constr]).
#[test]
fn kind2_declaration_image_generic_lambdas_in_templates() {
    let err = "import imggl;\nint main() { return gl::cons(1.5); }\n";
    let out = "3 4 5 97 0.5 | 12 15 6 9 | 6 5 6 7 | 6 7 3 | 5 9 8 6 | 5 3 5 5 9\n";
    let (_dir, errs) = image_round_trip("image-gl", "imggl", IMGGL, IMGGL_RUN, err, out);
    assert!(errs.contains("m.cppm:"), "{errs}");
}

/// WP-1360, spec/modules.md §11.11 "Forms carried by WP-1360": a
/// `noexcept` operand naming a later member (with a specialization the
/// module instantiates), a class named in its own base clause, an
/// implicit constructor named in a later type, a checked concept and a
/// function template with a deduced return type declared before its
/// definition. With the unit's source blanked an importer runs them,
/// its IR is the replay's, and the derived-to-base conversion is still
/// checked.
#[test]
fn kind2_declaration_image_wp1360_forms() {
    let src = "\
export module w;
export template <class T> struct counted {
  T &get() noexcept(noexcept(*cur)) { return *cur; }
  T *cur;
};
export inline int made() { int x = 1; counted<int> c{&x}; return c.get(); }
export template <class D> struct base { int twice() const { return 2 * static_cast<const D *>(this)->one(); } };
export struct derived : base<derived> { int one() const { return 21; } };
export struct other : base<other> { int one() const { return 1; } };
struct cmp { bool operator()(int a, int b) const { return a < b; } };
export struct fn {
  static auto go(int a, int b) noexcept(noexcept(cmp()(a, b))) -> decltype(cmp()(a, b)) { return cmp()(a, b); }
};
export template <class T> concept addable = requires(T t) { t + 1; };
static_assert(addable<int>);
export template <class T> auto inc(T t);
export template <class T> int via(T t) { return int(inc(t)); }
template <class T> auto inc(T t) { return t + 1; }
";
    let run = "\
import w;
#include <stdio.h>
static_assert(noexcept(counted<long>{}.get()) && noexcept(counted<int>{}.get()));
static_assert(!noexcept(fn::go(1, 2)) && addable<long>);
int main() {
  printf(\"%d %d %d %d\\n\", made(), derived{}.twice(), int(fn::go(1, 2)), via(2));
}
";
    let err = "import w;\nderived *p = static_cast<base<other> *>(nullptr);\n";
    let (_dir, errs) = image_round_trip("image-wp1360", "w", src, run, err, "1 42 1 3\n");
    assert!(errs.contains("cannot initialize a variable of type 'derived *'"), "{errs}");
}

/// WP-1368: overloaded member accesses in dependent calls (an implicit
/// `this` with a member template, `.` with a static candidate, a
/// using-declaration joining a base's members, a class template's
/// `this->f`, a private candidate) carry their candidate sets; the
/// importer's instantiations choose and check as the replayed source's.
#[test]
fn kind2_declaration_image_wp1368_forms() {
    let src = "\
export module w;
export struct vec { int a[2]; const int *begin() const { return a; } const int *end() const { return a + 2; } };
export struct dist_fn {
  long operator()(const int *f, const int *l, int) const { return l - f + 100; }
  template <class I> long operator()(I f, I l) const { return l - f; }
  template <class R> long operator()(R &&r) const { return operator()(r.begin(), r.end()); }
};
export struct obj { int f(int) const { return 1; } static int f(double) { return 3; } };
export template <class T> int dot(T t) { obj o; return o.f(t); }
struct base { int h(int) const { return 1; } };
export struct uses : base { using base::h; int h(long) const { return 3; } };
export template <class T> int used(T t) { uses d; return d.h(t); }
export template <class V> struct gen {
  V v;
  template <class I> V run(I i) { return this->run(i, v); }
  template <class I> V run(I i, V w) { return i + w; }
  V run(int *, V) { return -1; }
};
export struct priv { int p(long) const { return 1; } private: int p(int) const { return 2; } };
export template <class T> int callp(T t) { priv x; return x.p(t); }
";
    let run = "\
import w;
#include <stdio.h>
int main() {
  gen<int> g{5};
  printf(\"%ld %d %d %d %d %d %d\\n\", dist_fn{}(vec{}), dot(1), dot(1.5), used(1), used(1L), g.run(2), callp(1L));
}
";
    let err = "import w;\nint a = callp(1);\n";
    let (_dir, errs) = image_round_trip("image-wp1368", "w", src, run, err, "2 1 3 1 3 7 1\n");
    assert!(errs.contains("'p' is a private member of 'priv'"), "{errs}");
}

/// WP-1369, spec/modules.md §11.11 "Forms carried by WP-1369": functions
/// declared through a typedef (a later definition, a default argument a
/// redeclaration adds, a member), `decltype`/`__typeof` declarators, a
/// member of a base of an implicit instantiation and a member class of
/// one. With the unit's source blanked an importer runs them, its IR is
/// the replay's, and a redeclaration differing only in its return type
/// is still an error.
#[test]
fn kind2_declaration_image_wp1369_forms() {
    let src = "\
export module w;
export typedef int F(int);
export F twice;
export int twice(int x = 4) { return 2 * x; }
export struct S { F m; };
int S::m(int a) { return a + 1; }
export int k(int);
export decltype(k) dk;
export __typeof(k) tk;
int k(int a) { return a; }
int dk(int a) { return a * 3; }
int tk(int a) { return a * 5; }
template <class T> struct base { T v; T take(T d) { return v -= d; } };
template <class T> struct atom : base<T> {};
export struct latch { atom<long> a; long down(long u) { return a.take(u); } };
template <unsigned L> struct storage { struct type { alignas(8) unsigned char d[L]; }; };
export struct holder { void *p; storage<sizeof(p)>::type buf; };
";
    let run = "\
import w;
#include <stdio.h>
int main() {
  latch l{}; l.a.v = 9; l.down(2);
  printf(\"%d %d %d %d %ld %d\\n\", twice(), S{}.m(1), dk(2), tk(1), l.a.v, int(sizeof(holder)));
}
";
    let err = "import w;\nlong twice(int);\n";
    let (_dir, errs) = image_round_trip("image-wp1369", "w", src, run, err, "8 2 6 5 7 16\n");
    assert!(errs.contains("functions that differ only in their return type"), "{errs}");
}

/// `kiln++ -std=c++20 <args>` in `dir`: exit code, stdout, stderr.
fn kiln_stdout(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o: Output = Command::new(kilnpp())
        .arg("-std=c++20")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
}

/// WP-1744, spec/modules.md §11.6: a module file is already preprocessed:
/// `-E` and `-M` print nothing for it, with clang's warning (silenced by
/// `-Qunused-arguments`); `-fdump-ast` dumps the unit rebuilt from it;
/// under another `-std=` its fingerprint check reports the mismatch (no
/// "not implemented").
#[test]
fn module_file_input_modes() {
    let d = setup("modes");
    for mode in ["-E", "-M"] {
        let (code, out, err) = kiln_stdout(&d, &[mode, "m.pcm"]);
        assert_eq!((code, out.as_str()), (0, ""), "{mode}: {err}");
        assert_eq!(
            err,
            "kiln++: warning: m.pcm: previously preprocessed input \
             [-Wunused-command-line-argument]\n",
            "{mode}"
        );
    }
    let (code, out, err) = kiln_stdout(&d, &["-E", "-Qunused-arguments", "m.pcm"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "", ""));
    let (code, out, err) = kiln_stdout(&d, &["-fsyntax-only", "-fdump-ast", "m.pcm"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("TranslationUnitDecl\n"), "{out}");
    assert!(out.contains("FunctionDecl f 'int ()'") && out.contains("FunctionDecl g"), "{out}");
    let (code, _, err) = kiln_stdout(&d, &["-std=c++17", "-c", "m.pcm", "-o", "m17.o"]);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains(
            "error: module file 'm.pcm' was built with '-std=c++20' but the current \
             compilation uses '-std=c++17'"
        ) && err.contains("cannot be loaded due to a configuration mismatch"),
        "{err}"
    );
    assert!(!err.contains("not implemented"), "{err}");
}

/// WP-1744, spec/modules.md §2: `-E` performs a header-unit import for its
/// macros ([cpp.import]/5) and prints the import with the header's path as
/// found, as `clang++-22 -E` does given the header unit; the header's
/// tokens are not part of the output. Named-module directives stay text.
#[test]
fn preprocess_header_unit_import() {
    let d = scratch("pp-header-unit");
    std::fs::create_dir_all(d.join("inc")).unwrap();
    std::fs::write(d.join("h.h"), "#define HM 2\nint in_header;\n").unwrap();
    std::fs::write(d.join("inc/sy.h"), "#define SYSM 3\n").unwrap();
    std::fs::write(
        d.join("e.cpp"),
        "export module e;\nimport <sy.h>;\nexport import \"h.h\"; int q = HM;\nimport m;\n\
         #if SYSM == 3\nint z = SYSM + HM;\n#endif\n",
    )
    .unwrap();
    let (code, out, err) = kiln_stdout(&d, &["-E", "-P", "-Iinc", "e.cpp"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert_eq!(
        out,
        "export module e;\nimport \"inc/sy.h\";\nexport import \"./h.h\"; int q = 2;\nimport m;\n\
         int z = 3 + 2;\n"
    );
    // The header unit's files are dependencies.
    let (code, out, err) = kiln_stdout(&d, &["-M", "-Iinc", "e.cpp"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "e.o: e.cpp inc/sy.h h.h\n");
    // Before C++20 there are no module directives: all of it is text.
    let (code, out, err) = kiln_stdout(&d, &["-std=c++17", "-E", "-P", "-Iinc", "e.cpp"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    assert!(out.contains("import <sy.h>;\nexport import \"h.h\"; int q = HM;"), "{out}");
}

/// WP-1744, WP-4187 (spec/modules.md §11.6 "Header-unit module files"):
/// `-fmodule-header[=user|system]` and the header-unit `-x` types write a
/// header unit's module file, and `-fmodule-file=<path>` imports it in
/// place of building the header from its source when the primary text matches.
#[test]
fn header_unit_module_files() {
    let d = scratch("header-unit-files");
    std::fs::create_dir_all(d.join("inc")).unwrap();
    std::fs::create_dir_all(d.join("q")).unwrap();
    let header = d.join("h.h");
    let original = "#pragma once\n#define HV 7\ninline constexpr int hf() { return 7; }\n";
    let edited = "#pragma once\n#define HV 9\ninline constexpr int hf() { return 8; }\n";
    assert_eq!(original.len(), edited.len());
    std::fs::write(&header, original).unwrap();
    let mtime = std::fs::metadata(&header).unwrap().modified().unwrap();
    let changed_mtime = mtime + std::time::Duration::from_secs(4);
    let set_changed_mtime = || {
        std::fs::File::options()
            .write(true)
            .open(&header)
            .unwrap()
            .set_modified(changed_mtime)
            .unwrap();
    };
    std::fs::write(d.join("inc/sy.h"), "#define SV 3\n").unwrap();
    std::fs::write(d.join("q/qh.h"), "#define QV 5\n").unwrap();
    let user = "import \"h.h\";\nimport <sy.h>;\nstatic_assert(hf() == 7 && HV == 7 && SV == 3);\n";
    std::fs::write(d.join("u.cpp"), user).unwrap();
    // `<stem>.pcm` by default; no warning (the header is not promoted
    // from C, and `#pragma once` is in a header).
    let o = kiln(&d, &["-fmodule-header", "h.h"]);
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    assert!(std::fs::read(d.join("h.pcm")).unwrap().starts_with(b"KILNBMI\0"));
    ok(&d, &["-fmodule-header=system", "-Iinc", "sy.h"]);
    ok(&d, &["-fmodule-header=user", "-Iq", "qh.h", "-o", "qh.pcm"]);
    ok(&d, &["-x", "c++-header-unit-header", "h.h", "-o", "hx.pcm"]);
    // No nameless-form warning: a header unit is always given by path.
    let o = kiln(
        &d,
        &["-fsyntax-only", "-Iinc", "-fmodule-file=h.pcm", "-fmodule-file=sy.pcm", "u.cpp"],
    );
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    // A touch preserves the prebuilt unit and its dependency list.
    set_changed_mtime();
    let compile = ["-c", "-Iinc", "-fmodule-file=h.pcm", "-fmodule-file=sy.pcm", "u.cpp", "-MD"];
    ok(&d, &compile);
    let depfile = d.join("u.d");
    assert_eq!(std::fs::read_to_string(&depfile).unwrap(), "u.o: h.pcm sy.pcm u.cpp\n");

    // The same size and changed mtime now accompany different bytes.
    // The import rebuilds the header and records both it and the PCM.
    std::fs::write(&header, edited).unwrap();
    set_changed_mtime();
    std::fs::write(
        d.join("u.cpp"),
        "import \"h.h\";\nimport <sy.h>;\nstatic_assert(hf() == 8 && HV == 9 && SV == 3);\n",
    )
    .unwrap();
    ok(&d, &compile);
    assert_eq!(std::fs::read_to_string(&depfile).unwrap(), "u.o: h.pcm sy.pcm u.cpp h.h\n");
    // Without it the header is built from its source, as before.
    ok(&d, &["-fsyntax-only", "-Iinc", "-fmodule-file=sy.pcm", "u.cpp"]);

    // A named module built against the header unit records its module
    // file: the module's importer needs neither the header nor the flag.
    std::fs::write(&header, original).unwrap();
    ok(&d, &["-fmodule-header", "h.h"]);
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nimport \"h.h\";\nexport constexpr int mf() { return hf() + HV; }\n",
    )
    .unwrap();
    ok(&d, &["-fmodule-file=h.pcm", "--precompile", "m.cppm", "-o", "m.pcm"]);
    std::fs::rename(d.join("h.h"), d.join("h.away")).unwrap();
    std::fs::write(d.join("mu.cpp"), "import m;\nstatic_assert(mf() == 14);\n").unwrap();
    ok(&d, &["-fsyntax-only", "-fmodule-file=m=m.pcm", "mu.cpp"]);
    std::fs::rename(d.join("h.away"), d.join("h.h")).unwrap();
    // A header-unit `-x` input of a compile is built beside the others.
    std::fs::write(d.join("b.cpp"), "int main() { return 0; }\n").unwrap();
    std::fs::remove_file(d.join("h.pcm")).unwrap();
    ok(&d, &["-x", "c++-user-header", "h.h", "-x", "c++", "-c", "b.cpp"]);
    assert!(d.join("h.pcm").is_file() && d.join("b.o").is_file());
    // clang's errors: a header not found by its lookup, and a module
    // declaration in a header unit.
    let o = kiln(&d, &["-fmodule-header=user", "qh.h"]);
    assert_eq!(o.code, 1);
    assert!(
        o.stderr.starts_with("fatal error: module header file 'qh.h' not found\n"),
        "{}",
        o.stderr
    );
    std::fs::write(d.join("bad.h"), "export module bad;\nint x;\n").unwrap();
    let o = kiln(&d, &["-fmodule-header", "bad.h"]);
    assert_eq!(o.code, 1);
    assert!(
        o.stderr.starts_with(
            "bad.h:1:8: error: 'module' declaration found while building header unit\n"
        ),
        "{}",
        o.stderr
    );
}

fn precompile_carried_header_unit(dir: &Path, search: &[&str]) {
    use kiln_pp::bmi;

    let mut args = search.to_vec();
    args.extend(["-fmodule-header=user", "-fkiln-bmi-kind=2", "hu.h", "-o", "hu.pcm"]);
    ok(dir, &args);
    let capsule = bmi::read_file(&dir.join("hu.pcm")).unwrap();
    assert!(capsule.section(bmi::SECTION_CONSTS).is_some(), "kind-2 constant results");
}

#[test]
fn live_header_unit_recomputes_constants_after_a_nested_edit() {
    let d = scratch("header-unit-live-nested-edit");
    let dep = d.join("dep.h");
    std::fs::write(d.join("hu.h"), "#include \"wrapper.h\"\n").unwrap();
    std::fs::write(d.join("wrapper.h"), "#include \"dep.h\"\n").unwrap();
    let original = "#define DEP 3\ninline constexpr int value = DEP;\n";
    let edited = original.replace('3', "5");
    assert_eq!(original.len(), edited.len());
    std::fs::write(&dep, original).unwrap();
    let mtime = std::fs::metadata(&dep).unwrap().modified().unwrap();
    precompile_carried_header_unit(&d, &[]);

    let consumer = d.join("u.cpp");
    let use_pcm =
        ["-fsyntax-only", "-fmodule-file=hu.pcm", "-fconstexpr-report=header.json", "u.cpp"];
    std::fs::write(&consumer, "import \"hu.h\";\nstatic_assert(DEP == 3 && value == 3);\n")
        .unwrap();
    ok(&d, &use_pcm);
    let unchanged = report(&d.join("header.json"));
    assert!(!unchanged.iter().any(|(loc, _)| loc.contains("dep.h:")), "{unchanged:?}");
    let mut unverified = kiln_pp::bmi::read_file(&d.join("hu.pcm")).unwrap();
    assert!(unverified.header_input_digest.is_some());
    unverified.header_input_digest = None;
    std::fs::write(d.join("unverified.pcm"), kiln_pp::bmi::write(&unverified)).unwrap();
    ok(
        &d,
        &[
            "-fsyntax-only",
            "-fmodule-file=unverified.pcm",
            "-fconstexpr-report=header.json",
            "u.cpp",
        ],
    );
    let unverified = report(&d.join("header.json"));
    assert!(unverified.iter().any(|(loc, _)| loc.contains("dep.h:")), "{unverified:?}");

    std::fs::write(&dep, edited).unwrap();
    std::fs::File::options().write(true).open(&dep).unwrap().set_modified(mtime).unwrap();
    std::fs::write(&consumer, "import \"hu.h\";\nstatic_assert(DEP == 5 && value == 5);\n")
        .unwrap();
    ok(&d, &use_pcm);
    let changed = report(&d.join("header.json"));
    assert!(changed.iter().any(|(loc, _)| loc.contains("dep.h:")), "{changed:?}");
}

#[test]
fn live_header_unit_reuses_constants_with_requested_include_spelling() {
    let d = scratch("header-unit-requested-include-spelling");
    std::fs::create_dir(d.join("inc")).unwrap();
    std::fs::write(d.join("hu.h"), "#include <dep.h>\n").unwrap();
    std::fs::write(d.join("inc/dep.h"), "inline constexpr int value = 5;\n").unwrap();
    std::fs::write(d.join("u.cpp"), "import \"hu.h\";\nstatic_assert(value == 5);\n").unwrap();
    let search = ["-Iinc//", "-fkiln-source-path-style=gcc"];
    precompile_carried_header_unit(&d, &search);
    let capsule = kiln_pp::bmi::read_file(&d.join("hu.pcm")).unwrap();
    assert!(capsule.includes.iter().any(|entry| {
        entry.hit.as_ref().and_then(|hit| hit.path.as_deref()) == Some("inc//dep.h")
    }));

    let mut args = search.to_vec();
    args.extend([
        "-fsyntax-only",
        "-fmodule-file=hu.pcm",
        "-fconstexpr-report=header.json",
        "u.cpp",
    ]);
    ok(&d, &args);
    let unchanged = report(&d.join("header.json"));
    assert!(!unchanged.iter().any(|(loc, _)| loc.contains("dep.h:")), "{unchanged:?}");
}

#[test]
fn live_header_unit_recomputes_constants_when_lookup_changes() {
    let search = ["-Iearlier", "-Ilater"];
    for (name, directives, fallback) in [
        ("shadowed-include", "#include <dep.h>\n", Some("#define DEP 3\n")),
        (
            "new-has-include-hit",
            "#if __has_include(<dep.h>)\n#define DEP 5\n#else\n#define DEP 3\n#endif\n",
            None,
        ),
    ] {
        let d = scratch(name);
        for path in ["earlier", "later"] {
            std::fs::create_dir(d.join(path)).unwrap();
        }
        if let Some(text) = fallback {
            std::fs::write(d.join("later/dep.h"), text).unwrap();
        }
        // The left operand keeps the initializer's cache key in the primary file.
        let source = format!("{directives}inline constexpr int value = 0 + DEP;\n");
        std::fs::write(d.join("hu.h"), source).unwrap();
        precompile_carried_header_unit(&d, &search);

        std::fs::write(d.join("earlier/dep.h"), "#define DEP 5\n").unwrap();
        std::fs::write(
            d.join("u.cpp"),
            "import \"hu.h\";\nstatic_assert(DEP == 5 && value == 5);\n",
        )
        .unwrap();
        let mut args = search.to_vec();
        args.extend(["-fsyntax-only", "-fmodule-file=hu.pcm", "u.cpp"]);
        ok(&d, &args);
    }
}

#[test]
fn live_header_unit_recomputes_with_changed_feature_queries() {
    for (feature, flag, with_includes) in [
        ("undefined_behavior_sanitizer", "-fsanitize=undefined", true),
        ("undefined_behavior_sanitizer", "-fsanitize=undefined", false),
        ("memory_sanitizer", "-fsanitize=memory", false),
        ("coverage_sanitizer", "-fsanitize=fuzzer-no-link", false),
    ] {
        let d = scratch("header-unit-changed-feature-query");
        let (enabled, disabled) = if with_includes {
            std::fs::write(d.join("yes.h"), "#define DEP 1\n").unwrap();
            std::fs::write(d.join("no.h"), "#define DEP 0\n").unwrap();
            ("#include \"yes.h\"", "#include \"no.h\"")
        } else {
            ("#define DEP 1", "#define DEP 0")
        };
        std::fs::write(
            d.join("hu.h"),
            format!(
                "#if __has_feature({feature})\n{enabled}\n#else\n{disabled}\n#endif\n\
                 constexpr int id(int n) {{ return n; }}\ninline constexpr int value = id(DEP);\n"
            ),
        )
        .unwrap();
        precompile_carried_header_unit(&d, &[]);
        std::fs::write(
            d.join("u.cpp"),
            "import \"hu.h\";\nstatic_assert(DEP == 1 && value == 1);\n",
        )
        .unwrap();
        ok(&d, &[flag, "-fsyntax-only", "u.cpp"]);
        ok(&d, &[flag, "-fsyntax-only", "-fmodule-file=hu.pcm", "u.cpp"]);
    }
}

#[test]
fn live_header_unit_recomputes_with_changed_lexing() {
    let d = scratch("header-unit-changed-lexer");
    std::fs::write(d.join("dep.h"), "// Keep a recorded include in the capsule.\n").unwrap();
    std::fs::write(
        d.join("hu.h"),
        "#include \"dep.h\"\n#define N sizeof(\"??=\")\ninline constexpr auto n = sizeof(\"??=\");\n",
    )
    .unwrap();
    precompile_carried_header_unit(&d, &[]);
    std::fs::write(d.join("u.cpp"), "import \"hu.h\";\nstatic_assert(N == 2 && n == 2);\n")
        .unwrap();
    ok(&d, &["-trigraphs", "-fsyntax-only", "u.cpp"]);
    ok(&d, &["-trigraphs", "-fsyntax-only", "-fmodule-file=hu.pcm", "u.cpp"]);
}

#[test]
fn live_header_unit_recomputes_with_changed_command_line_macros() {
    let d = scratch("header-unit-changed-command-line-macros");
    std::fs::write(d.join("hu.h"), "inline constexpr int value = 0 + DEP;\n").unwrap();
    precompile_carried_header_unit(&d, &["-DDEP=1"]);
    // Direct replay keeps the producer's predefines. The enclosing
    // configuration still has to agree before it can reuse constants.
    std::fs::write(d.join("u.cpp"), "import \"hu.h\";\nstatic_assert(value == 1);\n").unwrap();
    for (flag, recompute) in [("-DDEP=1", false), ("-DDEP=2", true), ("-UDEP", true)] {
        ok(
            &d,
            &[
                flag,
                "-fsyntax-only",
                "-fmodule-file=hu.pcm",
                "-fconstexpr-report=header.json",
                "u.cpp",
            ],
        );
        let evaluations = report(&d.join("header.json"));
        assert_eq!(
            evaluations.iter().any(|(loc, _)| loc.contains("hu.h:")),
            recompute,
            "{flag}: {evaluations:?}"
        );
    }
}

#[test]
fn live_header_unit_recomputes_with_forced_include() {
    let d = scratch("header-unit-forced-include");
    std::fs::write(d.join("forced.h"), "#define DEP 5\n").unwrap();
    std::fs::write(d.join("hu.h"), "inline constexpr int value = 0 + DEP;\n").unwrap();
    precompile_carried_header_unit(&d, &["-include", "forced.h"]);
    let capsule = kiln_pp::bmi::read_file(&d.join("hu.pcm")).unwrap();
    assert!(capsule.header_input_digest.is_none());
    std::fs::write(d.join("u.cpp"), "import \"hu.h\";\nstatic_assert(value == 5);\n").unwrap();
    ok(
        &d,
        &[
            "-include",
            "forced.h",
            "-fsyntax-only",
            "-fmodule-file=hu.pcm",
            "-fconstexpr-report=header.json",
            "u.cpp",
        ],
    );
    let evaluations = report(&d.join("header.json"));
    assert!(evaluations.iter().any(|(loc, _)| loc.contains("hu.h:")), "{evaluations:?}");
}

#[test]
fn live_header_unit_recomputes_only_for_overlapping_known_header_units() {
    let d = scratch("header-unit-overlap");
    std::fs::write(d.join("dep.h"), "inline constexpr int value = 5;\n").unwrap();
    std::fs::write(d.join("other.h"), "inline constexpr int other = 3;\n").unwrap();
    std::fs::write(d.join("hu.h"), "#include \"./dep.h\"\n").unwrap();
    precompile_carried_header_unit(&d, &[]);
    ok(&d, &["-fmodule-header=user", "other.h", "-o", "other.pcm"]);
    ok(&d, &["-fmodule-header=user", "dep.h", "-o", "dep.pcm"]);

    for (extra_flags, first_import, recompute) in [
        (None, "", false),
        (Some("-fmodule-file=other.pcm"), "", false),
        (Some("-fmodule-file=other.pcm"), "import \"other.h\";\n", false),
        (None, "import \"other.h\";\n", false),
        (Some("-fmodule-file=dep.pcm"), "", true),
    ] {
        let source = format!("{first_import}import \"hu.h\";\nstatic_assert(value == 5);\n");
        std::fs::write(d.join("u.cpp"), source).unwrap();
        let mut args =
            vec!["-fsyntax-only", "-fmodule-file=hu.pcm", "-fconstexpr-report=header.json"];
        args.extend(extra_flags);
        args.push("u.cpp");
        ok(&d, &args);
        let evaluations = report(&d.join("header.json"));
        assert_eq!(
            evaluations.iter().any(|(loc, _)| loc.contains("dep.h:")),
            recompute,
            "{args:?}: {evaluations:?}"
        );
    }
}

#[test]
fn live_header_unit_recomputes_for_overlapping_recorded_source() {
    let d = scratch("header-unit-overlap-recorded-fallback");
    std::fs::write(d.join("dep.h"), "#define DEP 1\n").unwrap();
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nimport \"dep.h\";\nexport constexpr int captured = DEP;\n",
    )
    .unwrap();
    ok(&d, &["--precompile", "-fkiln-bmi-kind=1", "m.cppm", "-o", "m.pcm"]);
    let named = kiln_pp::bmi::read_file(&d.join("m.pcm")).unwrap();
    assert!(named.imports.is_empty(), "the named unit captured dep.h from source");

    // The size change makes the named replay allocate a recorded fallback.
    std::fs::write(d.join("dep.h"), "#define DEP 17\n").unwrap();
    std::fs::write(d.join("hu.h"), "#include \"dep.h\"\ninline constexpr int value = 0 + DEP;\n")
        .unwrap();
    precompile_carried_header_unit(&d, &[]);
    for (imports, recompute) in
        [("import m;\nimport \"hu.h\";\n", true), ("import \"hu.h\";\nimport m;\n", false)]
    {
        let source = format!("{imports}static_assert(captured == 1 && value == 17);\n");
        std::fs::write(d.join("u.cpp"), source).unwrap();
        ok(
            &d,
            &[
                "-fsyntax-only",
                "-fmodule-file=m=m.pcm",
                "-fmodule-file=hu.pcm",
                "-fconstexpr-report=header.json",
                "u.cpp",
            ],
        );
        let evaluations = report(&d.join("header.json"));
        assert_eq!(
            evaluations.iter().any(|(loc, _)| loc.contains("hu.h:")),
            recompute,
            "{imports:?}: {evaluations:?}"
        );
    }
}

#[test]
fn live_header_unit_recomputes_if_counter_can_change_the_dependency_path() {
    let d = scratch("header-unit-counter-lookups");
    // WP-4208 tracks finer evidence for a counter that cannot affect the
    // input tree. This counter determines which source is entered.
    std::fs::write(
        d.join("hu.h"),
        "#if __COUNTER__ == 0\n#include \"a.h\"\n#else\n#include \"b.h\"\n#endif\n\
         inline constexpr int value = 0 + DEP;\n",
    )
    .unwrap();
    std::fs::write(d.join("a.h"), "#define DEP 3\n").unwrap();
    std::fs::write(d.join("b.h"), "#define DEP 5\n").unwrap();
    precompile_carried_header_unit(&d, &[]);
    std::fs::write(
        d.join("u.cpp"),
        "static_assert(__COUNTER__ == 0);\nimport \"hu.h\";\n\
         static_assert(DEP == 5 && value == 5);\n",
    )
    .unwrap();
    ok(&d, &["-fsyntax-only", "-fmodule-file=hu.pcm", "u.cpp"]);
}

#[test]
fn live_header_unit_recomputes_when_the_date_changes_an_include_query() {
    let d = scratch("header-unit-date-lookup");
    std::fs::write(d.join("Jan  1 1970"), "#define DEP 7\n").unwrap();
    std::fs::write(
        d.join("hu.h"),
        "#if __has_include(__DATE__)\n#include __DATE__\n#else\n#define DEP 8\n#endif\n\
         inline constexpr int value = 0 + DEP;\n",
    )
    .unwrap();
    std::fs::write(d.join("u.cpp"), "import \"hu.h\";\nstatic_assert(DEP == 8 && value == 8);\n")
        .unwrap();
    let run = |epoch: &str, args: &[&str]| {
        let out = Command::new(kilnpp())
            .arg("-std=c++20")
            .args(args)
            .env_remove("KILN_REPRODUCIBLE_TIME")
            .env("SOURCE_DATE_EPOCH", epoch)
            .current_dir(&d)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    run("0", &["-fmodule-header=user", "-fkiln-bmi-kind=2", "hu.h", "-o", "hu.pcm"]);
    let capsule = kiln_pp::bmi::read_file(&d.join("hu.pcm")).unwrap();
    assert!(capsule.section(kiln_pp::bmi::SECTION_CONSTS).is_some());
    assert!(capsule.header_input_digest.is_none());
    run("86400", &["-fsyntax-only", "-fmodule-file=hu.pcm", "u.cpp"]);
}

#[test]
fn live_header_unit_recomputes_when_a_remapped_base_file_changes_an_include_query() {
    let d = scratch("header-unit-base-file-lookup");
    std::fs::write(
        d.join("hu.h"),
        "#define JOIN(a, b) a ## b\n\
         #if __has_include(JOIN(__BASE_, FILE__))\n#define DEP 8\n#else\n#define DEP 7\n#endif\n\
         inline constexpr int value = 0 + DEP;\n",
    )
    .unwrap();
    precompile_carried_header_unit(
        &d,
        &["-fmacro-prefix-map=./hu.h=missing.h", "-fmacro-prefix-map=hu.h=missing.h"],
    );
    let capsule = kiln_pp::bmi::read_file(&d.join("hu.pcm")).unwrap();
    assert!(capsule.header_input_digest.is_none());
    std::fs::write(d.join("u.cpp"), "import \"hu.h\";\nstatic_assert(DEP == 8 && value == 8);\n")
        .unwrap();
    ok(&d, &["-fsyntax-only", "-fmodule-file=hu.pcm", "u.cpp"]);
}

#[test]
fn live_header_unit_recomputes_when_the_fp_evaluation_method_changes() {
    let d = scratch("header-unit-fp-eval-lookup");
    std::fs::write(
        d.join("hu.h"),
        "#if __FLT_EVAL_METHOD__ == 0\n#include \"a.h\"\n#else\n#include \"b.h\"\n#endif\n\
         inline constexpr int value = 0 + DEP;\n",
    )
    .unwrap();
    std::fs::write(d.join("a.h"), "#define DEP 3\n").unwrap();
    std::fs::write(d.join("b.h"), "#define DEP 5\n").unwrap();
    precompile_carried_header_unit(&d, &["-ffp-eval-method=source"]);
    let capsule = kiln_pp::bmi::read_file(&d.join("hu.pcm")).unwrap();
    assert!(capsule.header_input_digest.is_some());
    std::fs::write(d.join("u.cpp"), "import \"hu.h\";\nstatic_assert(DEP == 5 && value == 5);\n")
        .unwrap();
    ok(&d, &["-ffp-eval-method=double", "-fsyntax-only", "-fmodule-file=hu.pcm", "u.cpp"]);
}

#[test]
fn source_only_header_unit_reuses_carried_constants() {
    let d = scratch("header-unit-carried-constants");
    std::fs::write(d.join("hu.h"), "inline constexpr int value = 3;\n").unwrap();
    precompile_carried_header_unit(&d, &[]);
    std::fs::write(d.join("u.cpp"), "import \"hu.h\";\nstatic_assert(value == 3);\n").unwrap();

    ok(&d, &["-fsyntax-only", "-fconstexpr-report=live.json", "u.cpp"]);
    let live = report(&d.join("live.json"));
    assert!(live.iter().any(|(loc, _)| loc.contains("hu.h:")), "{live:?}");
    ok(&d, &["-fsyntax-only", "-fmodule-file=hu.pcm", "-fconstexpr-report=carried.json", "u.cpp"]);
    let carried = report(&d.join("carried.json"));
    assert!(!carried.iter().any(|(loc, _)| loc.contains("hu.h:")), "{carried:?}");
}

#[test]
fn captured_header_unit_recomputes_with_parent_inputs() {
    let d = scratch("header-unit-captured-constants");
    let dep = d.join("dep.h");
    std::fs::write(&dep, "inline constexpr int nested = 3;\n").unwrap();
    std::fs::write(d.join("hu.h"), "#include \"dep.h\"\n").unwrap();
    precompile_carried_header_unit(&d, &[]);
    for captured in [3, 5] {
        std::fs::write(&dep, format!("inline constexpr int nested = {captured};\n")).unwrap();
        std::fs::write(
            d.join("m.cppm"),
            format!(
                "export module m;\nimport \"hu.h\";\nstatic_assert(nested == {captured});\n\
                     export constexpr int value = nested;\n"
            ),
        )
        .unwrap();
        ok(
            &d,
            &["--precompile", "-fkiln-bmi-kind=1", "-fmodule-file=hu.pcm", "m.cppm", "-o", "m.pcm"],
        );

        std::fs::write(&dep, "inline constexpr int nested = 7;\n").unwrap();
        std::fs::write(
            d.join("u.cpp"),
            format!("import m;\nstatic_assert(value == {captured});\n"),
        )
        .unwrap();
        ok(
            &d,
            &[
                "-fsyntax-only",
                "-fmodule-file=m=m.pcm",
                "-fconstexpr-report=captured.json",
                "u.cpp",
            ],
        );
        let replay = report(&d.join("captured.json"));
        assert_eq!(
            replay.iter().any(|(loc, _)| loc.contains("dep.h:")),
            captured != 3,
            "{replay:?}"
        );
    }
}

#[test]
fn a_rebuilt_header_unit_is_recorded_as_source() {
    let d = scratch("header-unit-rebuilt-inputs");
    std::fs::write(d.join("h.h"), "#define HV 7\n").unwrap();
    ok(&d, &["-fmodule-header", "h.h"]);
    std::fs::write(d.join("h.h"), "#define HV 8\n").unwrap();
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nimport \"h.h\";\nexport constexpr int value = HV;\n",
    )
    .unwrap();
    ok(&d, &["--precompile", "-fmodule-file=h.pcm", "m.cppm", "-o", "m.pcm"]);
    let capsule = kiln_pp::bmi::read_file(&d.join("m.pcm")).unwrap();
    assert!(capsule.imports.is_empty(), "{:?}", capsule.imports);

    std::fs::remove_file(d.join("h.h")).unwrap();
    std::fs::remove_file(d.join("h.pcm")).unwrap();
    std::fs::write(d.join("u.cpp"), "import m;\nstatic_assert(value == 8);\n").unwrap();
    ok(&d, &["-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
}

#[test]
fn live_header_unit_refreshes_text_loaded_by_named_replay() {
    let d = scratch("header-unit-live-after-replay");
    let producer = d.join("producer");
    std::fs::create_dir(&producer).unwrap();
    let header = "#define HV 7\n#ifndef FROM_MODULE\ninline constexpr char source_path[] = __FILE__;\n#endif\n";
    std::fs::write(producer.join("h.h"), header).unwrap();
    ok(&producer, &["-fmodule-header", "h.h"]);
    std::fs::write(
        producer.join("m.cppm"),
        "module;\n#define FROM_MODULE\n#include \"h.h\"\nexport module m;\nexport constexpr int old_value = HV;\n",
    )
    .unwrap();
    ok(&producer, &["--precompile", "-fkiln-bmi-kind=1", "m.cppm", "-o", "m.pcm"]);
    std::fs::write(producer.join("h.h"), header.replace('7', "8")).unwrap();
    std::fs::write(
        d.join("u.cpp"),
        "import m;\nimport \"producer/h.h\";\nstatic_assert(old_value == 7 && HV == 8);\n\
         static_assert(source_path[sizeof(source_path) - sizeof(\"producer/h.h\")] == 'p');\n",
    )
    .unwrap();
    ok(
        &d,
        &[
            "-fsyntax-only",
            "-fmodule-file=m=producer/m.pcm",
            "-fmodule-file=producer/h.pcm",
            "u.cpp",
        ],
    );
}

#[test]
fn conflicting_header_unit_inputs_are_rejected_in_both_orders() {
    for nested in [false, true] {
        let d = scratch("header-unit-conflicting-inputs");
        let changed = d.join(if nested { "dep.h" } else { "hu.h" });
        let record = "struct Layout { char bytes[HU]; };\n";
        if nested {
            std::fs::write(d.join("hu.h"), format!("#include \"dep.h\"\n{record}")).unwrap();
        }
        let source = |value| format!("#define HU {value}\n{}", if nested { "" } else { record });
        std::fs::write(&changed, source(7)).unwrap();
        precompile_carried_header_unit(&d, &[]);
        for (module, value) in [("m", "captured"), ("n", "other")] {
            let cppm = format!("{module}.cppm");
            let pcm = format!("{module}.pcm");
            std::fs::write(
                d.join(&cppm),
                format!(
                    "export module {module};\nimport \"hu.h\";\nexport constexpr int {value} = sizeof(Layout);\n",
                ),
            )
            .unwrap();
            ok(&d, &["--precompile", "-fmodule-file=hu.pcm", &cppm, "-o", &pcm]);
        }
        let args = ["-fsyntax-only", "-fmodule-file=m=m.pcm", "-fmodule-file=hu.pcm", "u.cpp"];
        let check = "static_assert(captured == 7 && HU == 7 && sizeof(Layout) == 7);\n";
        #[cfg(unix)]
        let spellings = {
            std::os::unix::fs::symlink("hu.h", d.join("symlink.h")).unwrap();
            std::fs::hard_link(d.join("hu.h"), d.join("hardlink.h")).unwrap();
            ["hu.h", "symlink.h", "hardlink.h"]
        };
        #[cfg(not(unix))]
        let spellings = ["hu.h"];
        let imports = |name| {
            [
                (format!("import m;\nimport \"{name}\";\n"), name),
                (format!("import \"{name}\";\nimport m;\n"), "hu.h"),
            ]
        };
        for name in spellings {
            for (directives, _) in imports(name) {
                std::fs::write(d.join("u.cpp"), format!("{directives}{check}")).unwrap();
                ok(&d, &args);
            }
        }
        std::fs::write(&changed, source(8)).unwrap();
        for (import, check) in [
            ("import m;", "static_assert(captured == 7);"),
            ("import \"hu.h\";", "static_assert(HU == 8 && sizeof(Layout) == 8);"),
        ] {
            std::fs::write(d.join("u.cpp"), format!("{import}\n{check}\n")).unwrap();
            ok(&d, &args);
        }
        for name in spellings {
            for (directives, conflict) in imports(name) {
                std::fs::write(d.join("u.cpp"), &directives).unwrap();
                let o = kiln(&d, &args);
                assert_eq!(o.code, 1, "nested={nested}, {directives:?}: {}", o.stderr);
                let (_, message) = o.stderr.split_once("fatal error: ").unwrap();
                let want =
                    format!("header unit \"{conflict}\" has conflicting preprocessing inputs");
                assert_eq!(message.lines().next(), Some(want.as_str()), "{}", o.stderr);
            }
        }
        // A size change forces recorded fallback buffers. Identical captures
        // of the old primary and nested file still agree with each other.
        std::fs::write(&changed, source(11)).unwrap();
        std::fs::write(
            d.join("u.cpp"),
            "import m;\nimport n;\nstatic_assert(captured == 7 && other == 7);\n",
        )
        .unwrap();
        ok(
            &d,
            &[
                "-fsyntax-only",
                "-fmodule-file=m=m.pcm",
                "-fmodule-file=n=n.pcm",
                "-fmodule-file=hu.pcm",
                "u.cpp",
            ],
        );
    }
}

#[test]
fn header_unit_reuse_ignores_unconsulted_predefines_and_artifact_order() {
    let d = scratch("header-unit-consulted-predefines");
    std::fs::write(
        d.join("hu.h"),
        "#undef UNUSED_LOCAL\n#define UNUSED_LOCAL 7\n\
         #define JOIN(a,b) a##b\n\
         #if defined(FEATURE)\ninline constexpr int feature = 1;\n#else\ninline constexpr int feature = 0;\n#endif\n\
         #if JOIN(PAS, TED)\ninline constexpr int pasted = 1;\n#else\ninline constexpr int pasted = 0;\n#endif\n\
         #ifdef PRESENCE\ninline constexpr int presence = 1;\n#else\ninline constexpr int presence = 0;\n#endif\n\
         inline constexpr int local = UNUSED_LOCAL;\n",
    ).unwrap();
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nimport \"hu.h\";\nexport constexpr int captured = feature + pasted + presence + local;\n",
    ).unwrap();
    precompile_carried_header_unit(&d, &["-DPRESENCE=1"]);
    for producer in [vec!["-DPRESENCE=1"], vec!["-DPRESENCE=1", "-fmodule-file=hu.pcm"]] {
        ok(&d, &[producer.as_slice(), &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
        for imports in ["import m;\nimport \"hu.h\";\n", "import \"hu.h\";\nimport m;\n"] {
            std::fs::write(
                d.join("u.cpp"),
                format!("{imports}static_assert(captured == 8 && feature == 0 && pasted == 0 && presence == 1 && local == 7);\n"),
            ).unwrap();
            let base = [
                "-fsyntax-only",
                "-fmodule-file=m=m.pcm",
                "-DX=1",
                "-DUNUSED_LOCAL=0",
                "-DNDEBUG",
                "-O2",
                "-DPRESENCE=2",
                "u.cpp",
            ];
            ok(&d, &base);

            std::fs::write(d.join("u.cpp"), imports).unwrap();
            for (flag, name, value) in
                [("-DFEATURE=1", "FEATURE", "defined"), ("-DPASTED=1", "PASTED", "\"1\"")]
            {
                let output = kiln(&d, &[&base[..], &[flag]].concat());
                assert_eq!(output.code, 1, "{imports:?}: {}", output.stderr);
                assert!(
                    output.stderr.contains("header unit first imported here")
                        && output.stderr.contains("note: this import load"),
                    "{}",
                    output.stderr
                );
                let (before, after) = if imports.starts_with("import m") {
                    ("undefined", value)
                } else {
                    (value, "undefined")
                };
                let expected = format!("macro {name}: earlier {before}, now {after}");
                assert!(output.stderr.contains(&expected), "{}", output.stderr);
            }
        }
    }
}

#[test]
fn header_unit_resume_matches_include_next_after_search_rank_changes() {
    let d = scratch("header-unit-include-next");
    for dir in ["first", "second", "extra", "third", "queries"] {
        std::fs::create_dir(d.join(dir)).unwrap();
    }
    std::fs::write(
        d.join("hu.h"),
        "#include <dep.h>\n#if __has_include(<present.h>)\ninline constexpr int present = 1;\n#else\ninline constexpr int present = 0;\n#endif\n",
    ).unwrap();
    std::fs::write(
        d.join("first/dep.h"),
        "#if __has_include_next(<dep.h>)\n#include_next <dep.h>\n#endif\n",
    )
    .unwrap();
    std::fs::write(d.join("second/dep.h"), "inline constexpr int dependent = 7;\n").unwrap();
    std::fs::write(d.join("third/dep.h"), "inline constexpr int dependent = 8;\n").unwrap();
    std::fs::write(d.join("second/present.h"), "").unwrap();
    std::fs::write(d.join("queries/present.h"), "// different file, same query answer\n").unwrap();
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nimport \"hu.h\";\nexport constexpr int captured = dependent;\n",
    )
    .unwrap();
    precompile_carried_header_unit(&d, &["-Ifirst//", "-Isecond"]);
    ok(
        &d,
        &["-Ifirst//", "-Isecond", "-fmodule-file=hu.pcm", "--precompile", "m.cppm", "-o", "m.pcm"],
    );

    let first = format!("-I{}", d.join("first").display());
    for imports in ["import m;\nimport \"hu.h\";\n", "import \"hu.h\";\nimport m;\n"] {
        std::fs::write(
            d.join("u.cpp"),
            format!("{imports}static_assert(captured == 7 && dependent == 7 && present == 1);\n"),
        )
        .unwrap();
        let base = ["-fsyntax-only", "-fmodule-file=m=m.pcm", "-fmodule-file=hu.pcm", "u.cpp"];
        for search in [
            vec!["-Iextra", "-Ifirst/", "-Isecond"],
            vec!["-Iextra", &first, "-Isecond", "-isystem", "extra"],
            vec!["-Iqueries", &first, "-Isecond"],
        ] {
            ok(&d, &[&base[..], &search].concat());
        }
        std::fs::write(d.join("u.cpp"), imports).unwrap();
        for (search, reason) in [
            (vec!["-Iextra", "-Ifirst", "-Ithird"], "#include_next \"dep.h\""),
            (vec!["-isystem", "first", "-isystem", "second"], "system"),
        ] {
            let output = kiln(&d, &[&base[..], &search].concat());
            assert_eq!(output.code, 1, "{imports:?}: {}", output.stderr);
            assert!(
                output.stderr.contains("conflicting preprocessing inputs"),
                "{}",
                output.stderr
            );
            assert!(output.stderr.contains(reason), "{}", output.stderr);
            assert!(
                output.stderr.contains("earlier ") && output.stderr.contains(", now "),
                "{}",
                output.stderr
            );
        }

        std::fs::remove_file(d.join("second/present.h")).unwrap();
        let output = kiln(&d, &[&base[..], &["-Ifirst", "-Isecond"]].concat());
        assert_eq!(output.code, 1, "{imports:?}: {}", output.stderr);
        assert!(output.stderr.contains("__has_include \"present.h\""), "{}", output.stderr);
        std::fs::write(d.join("second/present.h"), "").unwrap();
    }
}

#[test]
fn header_unit_reuse_compares_embed_bytes_and_query_answers() {
    let d = scratch("header-unit-embed-inputs");
    std::fs::write(d.join("query.bin"), [1]).unwrap();
    std::fs::write(d.join("contents.bin"), [7]).unwrap();
    std::fs::write(
        d.join("hu.h"),
        "#if __has_embed(\"query.bin\") == __STDC_EMBED_FOUND__\n         inline constexpr bool found = true;\n#else\ninline constexpr bool found = false;\n#endif\n         inline constexpr unsigned char result[] = {\n#embed \"contents.bin\"\n};\n",
    ).unwrap();
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nimport \"hu.h\";\nexport constexpr int captured = result[0];\n",
    )
    .unwrap();
    ok(&d, &["-fmodule-header", "hu.h"]);
    ok(&d, &["-fmodule-file=hu.pcm", "--precompile", "m.cppm", "-o", "m.pcm"]);
    let args = ["-fsyntax-only", "-fmodule-file=m=m.pcm", "-fmodule-file=hu.pcm", "u.cpp"];

    for imports in ["import m;\nimport \"hu.h\";\n", "import \"hu.h\";\nimport m;\n"] {
        std::fs::write(d.join("query.bin"), [2, 3]).unwrap();
        std::fs::write(d.join("contents.bin"), [7]).unwrap();
        std::fs::write(
            d.join("u.cpp"),
            format!("{imports}static_assert(found && result[0] == 7 && captured == 7);\n"),
        )
        .unwrap();
        ok(&d, &args);

        std::fs::write(d.join("u.cpp"), imports).unwrap();
        for (resource, data, reason) in [
            ("query.bin", &[][..], "__has_embed \"query.bin\""),
            ("contents.bin", &[8][..], "#embed \"contents.bin\""),
        ] {
            std::fs::write(d.join(resource), data).unwrap();
            let output = kiln(&d, &args);
            assert_eq!(output.code, 1, "{imports:?}: {}", output.stderr);
            assert!(
                output.stderr.contains("conflicting preprocessing inputs")
                    && output.stderr.contains(reason),
                "{}",
                output.stderr
            );
            std::fs::write(d.join("query.bin"), [2, 3]).unwrap();
        }
    }
}

#[test]
fn reused_header_unit_keeps_its_own_transitive_artifact_mapping() {
    let d = scratch("header-unit-transitive-artifact");
    std::fs::write(
        d.join("leaf.h"),
        "#ifndef LEAF_VALUE\n#define LEAF_VALUE 99\n#endif\ninline constexpr int leaf = LEAF_VALUE;\n",
    ).unwrap();
    std::fs::write(d.join("hu.h"), "import \"leaf.h\";\ninline constexpr int outer = leaf;\n")
        .unwrap();
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nimport \"hu.h\";\nexport constexpr int captured = outer;\n",
    )
    .unwrap();
    ok(&d, &["-DLEAF_VALUE=7", "-fmodule-header", "leaf.h"]);
    ok(&d, &["-fmodule-file=leaf.pcm", "-fmodule-header", "hu.h"]);
    ok(&d, &["-fmodule-file=hu.pcm", "--precompile", "m.cppm", "-o", "m.pcm"]);
    for imports in ["import m;\nimport \"hu.h\";\n", "import \"hu.h\";\nimport m;\n"] {
        std::fs::write(
            d.join("u.cpp"),
            format!("{imports}static_assert(captured == 7 && outer == 7);\n"),
        )
        .unwrap();
        ok(&d, &["-fsyntax-only", "-fmodule-file=m=m.pcm", "-fmodule-file=hu.pcm", "u.cpp"]);
    }
}

#[test]
fn header_unit_reuse_checks_root_classification_in_same_context() {
    let d = scratch("header-unit-root-classification");
    std::fs::create_dir(d.join("inc")).unwrap();
    std::fs::write(d.join("inc/hu.h"), "inline constexpr int value = 7;\n").unwrap();
    for (imports, status) in [
        ("import <hu.h>;\nimport \"inc/hu.h\";\n", "earlier system, now user"),
        ("import \"inc/hu.h\";\nimport <hu.h>;\n", "earlier user, now system"),
    ] {
        std::fs::write(d.join("u.cpp"), imports).unwrap();
        let output = kiln(&d, &["-isystem", "inc", "-fsyntax-only", "u.cpp"]);
        assert_eq!(output.code, 1, "{imports:?}: {}", output.stderr);
        assert!(
            output.stderr.contains("conflicting preprocessing inputs")
                && output.stderr.contains(&format!("primary header classification: {status}")),
            "{}",
            output.stderr
        );
    }
}

#[test]
fn header_unit_replay_keeps_the_artifacts_source_spelling() {
    let d = scratch("header-unit-clang-path-queries");
    std::fs::create_dir(d.join("inc")).unwrap();
    std::fs::create_dir(d.join("different")).unwrap();
    std::fs::write(d.join("hu.h"), "#include <dep.h>\n").unwrap();
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nimport \"hu.h\";\nexport constexpr const char *captured = origin;\n",
    )
    .unwrap();
    let helper = d.join("location.h");
    let definition = "inline constexpr const char *source(const char *name = __builtin_FILE()) { return name; }\n";
    std::fs::write(&helper, definition).unwrap();
    std::fs::write(
        d.join("provider.cppm"),
        format!("export module provider;\nexport {definition}"),
    )
    .unwrap();
    ok(&d, &["--precompile", "provider.cppm", "-o", "provider.pcm"]);
    let textual = format!("#include \"{}\"\n", helper.display());
    let header_import = format!("import \"{}\";\n", helper.display());
    let provider = "-fmodule-file=provider=provider.pcm";
    let abs_inc = format!("-I{}", d.join("inc").display());
    let use_args =
        ["-fsyntax-only", "-fmodule-file=m=m.pcm", "-fmodule-file=hu.pcm", provider, "u.cpp"];
    for (observer, expected, helper_include) in [
        ("__FILE__", "inc/dep.h", ""),
        ("__builtin_FILE()", "inc/dep.h", ""),
        (
            "source<int>()",
            "inc/dep.h",
            "template<class T> constexpr const char *source() { return __builtin_FILE(); }\n",
        ),
        ("source()", "inc/dep.h", textual.as_str()),
        ("source()", "inc/dep.h", header_import.as_str()),
        ("source()", "inc/dep.h", "import provider;\n"),
        ("__FILE_NAME__", "dep.h", ""),
        ("__builtin_FILE_NAME()", "dep.h", ""),
        ("\"unchanged\"", "unchanged", "#include <source_location>\n"),
    ] {
        let dependency =
            format!("{helper_include}inline constexpr const char *origin = {observer};\n");
        std::fs::write(d.join("inc/dep.h"), &dependency).unwrap();
        std::fs::write(d.join("different/dep.h"), &dependency).unwrap();
        ok(&d, &["-Iinc//", provider, "-fmodule-header", "hu.h"]);
        ok(
            &d,
            &["-Iinc//", provider, "-fmodule-file=hu.pcm", "--precompile", "m.cppm", "-o", "m.pcm"],
        );
        for imports in ["import m;\nimport \"hu.h\";\n", "import \"hu.h\";\nimport m;\n"] {
            std::fs::write(
                d.join("u.cpp"),
                format!(
                    "{imports}static_assert(__builtin_strcmp(captured, \"{expected}\") == 0);\n\
                     static_assert(__builtin_strcmp(origin, \"{expected}\") == 0);\n"
                ),
            )
            .unwrap();
            ok(&d, &[&use_args[..], &["-Iinc/"]].concat());
            ok(&d, &[&use_args[..], &[abs_inc.as_str()]].concat());
            std::fs::write(d.join("u.cpp"), imports).unwrap();
            let output = kiln(&d, &[&use_args[..], &["-Idifferent"]].concat());
            assert_eq!(output.code, 1, "{observer}: {imports:?}: {}", output.stderr);
            assert!(
                output.stderr.contains("conflicting preprocessing inputs")
                    && output.stderr.contains("#include \"dep.h\": earlier ")
                    && output.stderr.contains(", now "),
                "{}",
                output.stderr
            );
        }
    }
}

#[test]
fn header_unit_builtin_spelling_is_separate_from_reported_locations() {
    let d = scratch("header-unit-builtin-and-reported-paths");
    let lib = d.join("lib");
    let app = d.join("app");
    std::fs::create_dir_all(lib.join("inc")).unwrap();
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        lib.join("inc/hu.h"),
        "inline constexpr const char *macro_path = __FILE__;\n\
         inline constexpr const char *builtin_path = __builtin_FILE();\n\
         inline int divisor(int x) { return 12 / x; }\n\
         template<class T> int broken(T x) { return x.missing; }\n",
    )
    .unwrap();
    let sanitize = "-fsanitize=undefined";
    let import = "-fmodule-file=../lib/hu.pcm";
    ok(&lib, &["-fmodule-header", sanitize, "./inc/hu.h", "-o", "hu.pcm"]);
    std::fs::write(
        app.join("u.cpp"),
        "import <hu.h>;\n\
         static_assert(__builtin_strcmp(macro_path, \"./inc/hu.h\") == 0);\n\
         static_assert(__builtin_strcmp(builtin_path, \"./inc/hu.h\") == 0);\n\
         int use(int x) { return divisor(x); }\n",
    )
    .unwrap();
    let include = "-I../lib/inc";
    ok(&app, &[import, include, sanitize, "-g", "-S", "-emit-llvm", "u.cpp", "-o", "u.ll"]);
    let ir = std::fs::read_to_string(app.join("u.ll")).unwrap();
    assert!(ir.contains("!DIFile(filename: \"../lib/inc/hu.h\""), "{ir}");
    assert!(ir.contains("c\"../lib/inc/hu.h\\00\""), "{ir}");
    assert!(ir.contains("__ubsan_handle_divrem_overflow"), "{ir}");

    std::fs::write(app.join("err.cpp"), "import <hu.h>;\nint use() { return broken(0); }\n")
        .unwrap();
    let output = kiln(&app, &[import, include, sanitize, "-fsyntax-only", "err.cpp"]);
    assert_eq!(output.code, 1, "{}", output.stderr);
    assert!(output.stderr.starts_with("../lib/inc/hu.h:4:"), "{}", output.stderr);
}

#[test]
fn source_header_unit_compares_only_observed_file_spellings() {
    let d = scratch("header-unit-observed-source-spelling");
    std::fs::create_dir(d.join("inc")).unwrap();
    std::fs::write(d.join("hu.h"), "#include <dep.h>\n").unwrap();
    std::fs::write(d.join("m.cppm"), "export module m;\nimport \"hu.h\";\n").unwrap();
    let abs_inc = format!("-I{}", d.join("inc").display());
    let calls_default = "static_assert(__builtin_strcmp(site(), \"u.cpp\") == 0);\n";
    for (source, observer, consumer) in [
        ("#include <source_location>\n", None, ""),
        (
            "inline constexpr const char *site(const char *p = __builtin_FILE()) { return p; }\n",
            None,
            calls_default,
        ),
        (
            "#include <source_location>\n\
             inline constexpr const char *site(std::source_location p = std::source_location::current()) { return p.file_name(); }\n",
            None,
            calls_default,
        ),
        ("inline constexpr const char *path = __FILE__;\n", Some("__FILE__"), ""),
        (
            "template<class T> const char *path() { return __builtin_FILE(); }\n",
            Some("__builtin_FILE"),
            "",
        ),
    ] {
        std::fs::write(d.join("inc/dep.h"), source).unwrap();
        ok(&d, &["-Iinc", "--precompile", "m.cppm", "-o", "m.pcm"]);
        for imports in ["import m;\nimport \"hu.h\";\n", "import \"hu.h\";\nimport m;\n"] {
            std::fs::write(d.join("u.cpp"), format!("{imports}{consumer}")).unwrap();
            let output = kiln(&d, &[&abs_inc, "-fsyntax-only", "-fmodule-file=m=m.pcm", "u.cpp"]);
            if let Some(observer) = observer {
                assert_eq!(output.code, 1, "{source}: {imports:?}: {}", output.stderr);
                assert!(
                    output.stderr.contains(&format!("source spelling observed by {observer}")),
                    "{}",
                    output.stderr
                );
            } else {
                assert_eq!(output.code, 0, "{imports:?}: {}", output.stderr);
            }
        }
    }
}

/// The file of a source-location builtin in a macro invocation is that of
/// the invocation's end (WP-5556): the header unit's own path here, though
/// the builtin is written in a file it includes. A second import under
/// another spelling would change the value, so it is refused.
#[test]
fn header_unit_path_observed_at_the_end_of_a_macro_invocation() {
    let d = scratch("header-unit-observed-invocation-end");
    let unit = "#define ID(...) __VA_ARGS__\n#include \"open.inc\"\n); }\n";
    std::fs::write(d.join("hu.h"), unit).unwrap();
    std::os::unix::fs::symlink("hu.h", d.join("hv.h")).unwrap();
    std::fs::write(d.join("u.cpp"), "import \"hu.h\";\nimport \"hv.h\";\n").unwrap();
    for (builtin, observer) in [
        ("__builtin_FILE()", "__builtin_FILE"),
        ("__builtin_FILE_NAME()", "__builtin_FILE_NAME"),
        ("__builtin_source_location()", "__builtin_source_location"),
    ] {
        let open = format!("#include <source_location>\ninline auto f() {{ return ID({builtin}\n");
        std::fs::write(d.join("open.inc"), open).unwrap();
        let output = kiln(&d, &["-fsyntax-only", "u.cpp"]);
        assert_eq!(output.code, 1, "{builtin}: {}", output.stderr);
        assert!(
            output.stderr.contains(&format!("primary header path observed by {observer}: ")),
            "{builtin}: {}",
            output.stderr
        );
    }
}

#[test]
fn header_unit_capsule_compares_spellings_of_new_live_dependencies() {
    let d = scratch("header-unit-live-dependency-spelling");
    std::fs::create_dir(d.join("inc")).unwrap();
    std::fs::write(d.join("hu.h"), "#include <dep.h>\n").unwrap();
    std::fs::write(d.join("inc/dep.h"), "inline constexpr const char *origin = \"old\";\n")
        .unwrap();
    ok(&d, &["-Iinc", "-fmodule-header", "hu.h"]);

    std::fs::write(d.join("inc/dep.h"), "#include <fresh.h>\n").unwrap();
    std::fs::write(d.join("inc/fresh.h"), "inline constexpr const char *origin = __FILE__;\n")
        .unwrap();
    std::fs::write(d.join("m.cppm"), "export module m;\nimport \"hu.h\";\n").unwrap();
    ok(&d, &["-Iinc", "-fmodule-file=hu.pcm", "--precompile", "m.cppm"]);
    let abs_inc = format!("-I{}", d.join("inc").display());

    for imports in ["import m;\nimport \"hu.h\";\n", "import \"hu.h\";\nimport m;\n"] {
        std::fs::write(d.join("u.cpp"), imports).unwrap();
        let output = kiln(
            &d,
            &[&abs_inc, "-fsyntax-only", "-fmodule-file=hu.pcm", "-fmodule-file=m=m.pcm", "u.cpp"],
        );
        assert_eq!(output.code, 1, "{imports:?}: {}", output.stderr);
        assert!(
            output.stderr.contains("#include \"fresh.h\"")
                && output.stderr.contains("source spelling observed by __FILE__"),
            "{}",
            output.stderr
        );
    }
}

#[test]
fn header_unit_input_comparison_keeps_requested_include_spelling() {
    let d = scratch("header-unit-input-spelling");
    std::fs::create_dir(d.join("inc")).unwrap();
    std::fs::write(d.join("hu.h"), "#include <dep.h>\n").unwrap();
    std::fs::write(
        d.join("inc/dep.h"),
        "#include \"leaf.h\"\ninline constexpr const char *origin = __builtin_FILE();\n\
         inline constexpr int value = 5;\n",
    )
    .unwrap();
    std::fs::write(
        d.join("inc/leaf.h"),
        "inline constexpr const char *leaf_origin = __builtin_FILE();\n",
    )
    .unwrap();
    let style = "-fkiln-source-path-style=gcc";
    precompile_carried_header_unit(&d, &["-Iinc//", style]);
    std::fs::write(
        d.join("m.cppm"),
        "export module m;\nimport \"hu.h\";\nexport constexpr const char *captured = origin;\n",
    )
    .unwrap();
    ok(
        &d,
        &["-Iinc//", style, "--precompile", "-fkiln-bmi-kind=1", "-fmodule-file=hu.pcm", "m.cppm"],
    );

    for imports in ["import m;\nimport \"hu.h\";\n", "import \"hu.h\";\nimport m;\n"] {
        let source = format!(
            "{imports}static_assert(__builtin_strcmp(origin, \"inc//dep.h\") == 0);\n\
             static_assert(__builtin_strcmp(captured, \"inc//dep.h\") == 0);\n\
             static_assert(__builtin_strcmp(leaf_origin, \"inc//leaf.h\") == 0);\n"
        );
        std::fs::write(d.join("u.cpp"), source).unwrap();
        let mut args = [
            "-Iinc//",
            style,
            "-fsyntax-only",
            "-fmodule-file=hu.pcm",
            "-fmodule-file=m=m.pcm",
            "u.cpp",
        ];
        ok(&d, &args);

        args[0] = "-Iinc/";
        ok(&d, &args);
    }
}

#[test]
fn textual_include_after_named_replay_uses_live_text() {
    let d = scratch("textual-include-live-after-replay");
    let producer = d.join("producer");
    let consumer = d.join("consumer");
    std::fs::create_dir(&producer).unwrap();
    std::fs::create_dir(&consumer).unwrap();
    std::fs::write(producer.join("wrapper.h"), "#include \"h.h\"\n").unwrap();
    std::fs::write(consumer.join("h.h"), "#define HV 9\n").unwrap();
    std::fs::write(
        producer.join("m.cppm"),
        "module;\n#include \"wrapper.h\"\nexport module m;\nexport constexpr int captured = HV;\n",
    )
    .unwrap();
    for mode in ["-fkiln-bmi-kind=1", "-fkiln-bmi-image"] {
        std::fs::write(producer.join("h.h"), "#pragma once\n#define HV 7\n").unwrap();
        ok(&producer, &["--precompile", mode, "m.cppm", "-o", "m.pcm"]);
        for live in [7, 8] {
            std::fs::write(producer.join("h.h"), format!("#pragma once\n#define HV {live}\n"))
                .unwrap();
            for file in ["h.h", "wrapper.h"] {
                let include = format!("#include \"../producer/{file}\"\n");
                for prefix in [format!("import m;\n{include}"), format!("{include}import m;\n")] {
                    std::fs::write(
                        consumer.join("u.cpp"),
                        format!("{prefix}static_assert(captured == 7 && HV == {live});\n"),
                    )
                    .unwrap();
                    let o = kiln(
                        &consumer,
                        &[
                            "-v",
                            "-fsyntax-only",
                            mode,
                            "-fmodule-file=m=../producer/m.pcm",
                            "u.cpp",
                        ],
                    );
                    assert_eq!(o.code, 0, "{mode}, {prefix:?}: {}", o.stderr);
                    if mode == "-fkiln-bmi-image" && prefix.starts_with("import") {
                        assert!(
                            o.stderr.contains("note: imported 'm' from its declaration image"),
                            "{}",
                            o.stderr
                        );
                    }
                }
            }
        }
    }
}

/// WP-1800, [module.import]/6 (spec/modules.md §3 "Header units"): a
/// non-inline definition of a function or variable with external linkage
/// is an error while a header unit is built, by `-fmodule-header` and at
/// an import; `-fsyntax-only` checks the header as a plain header.
#[test]
fn header_unit_external_definitions() {
    const WANT: [&str; 2] = [
        "e.h:2:5: error: non-inline external definitions are not permitted in C++ header units",
        "e.h:4:5: error: non-inline external definitions are not permitted in C++ header units",
    ];
    let d = scratch("header-unit-extdef");
    std::fs::write(
        d.join("e.h"),
        "#pragma once\nint ef() { return 1; }\ninline int ok1() { return 2; }\nint ev = 3;\n",
    )
    .unwrap();
    let o = kiln(&d, &["-fmodule-header", "e.h"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    let lines: Vec<&str> = o.stderr.lines().filter(|l| l.contains(": error:")).collect();
    assert_eq!(lines, WANT, "{}", o.stderr);
    assert!(!d.join("e.pcm").exists());
    let o = kiln(&d, &["-fsyntax-only", "-fmodule-header", "e.h"]);
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    std::fs::write(d.join("u.cpp"), "import \"e.h\";\nint main() { return ok1(); }\n").unwrap();
    // The import finds the header next to the importer: `./e.h`.
    let o = kiln(&d, &["-fsyntax-only", "u.cpp"]);
    assert_eq!(o.code, 1, "{}", o.stderr);
    let lines: Vec<String> =
        o.stderr.lines().filter(|l| l.contains(": error:")).map(|l| l.replace("./", "")).collect();
    assert_eq!(lines, WANT, "{}", o.stderr);
    // A source that includes the header is not a header unit.
    std::fs::write(d.join("i.cpp"), "#include \"e.h\"\nint main() { return ef(); }\n").unwrap();
    ok(&d, &["-fsyntax-only", "i.cpp"]);
}

/// WP-1801 (spec/modules.md §11.6): `-fmodule-header` with a source input
/// preprocesses it, as clang's driver does (its phases end before the
/// precompile phase), to `-o` or standard output; other inputs are
/// unused, and the phase options it leaves unclaimed are warned about.
#[test]
fn module_header_source_inputs() {
    let d = scratch("module-header-sources");
    std::fs::write(d.join("hm.h"), "#pragma once\ninline int hf() { return 1; }\n").unwrap();
    std::fs::write(d.join("src.cpp"), "#include \"hm.h\"\nint main() { return hf(); }\n").unwrap();
    let (code, plain, err) = kiln_stdout(&d, &["-E", "src.cpp"]);
    assert_eq!((code, err.as_str()), (0, ""));
    for flags in [
        &["-fmodule-header", "src.cpp"][..],
        &["-fmodule-header=user", "src.cpp"],
        &["-fmodule-header=system", "src.cpp"],
        &["-fmodule-header", "--precompile", "src.cpp"],
    ] {
        let (code, out, err) = kiln_stdout(&d, flags);
        assert_eq!((code, err.as_str()), (0, ""), "{flags:?}");
        assert_eq!(out, plain, "{flags:?}");
    }
    // `-o` takes the text, whatever its name.
    ok(&d, &["-fmodule-header", "src.cpp", "-o", "srcY"]);
    assert_eq!(std::fs::read_to_string(d.join("srcY")).unwrap(), plain);
    // A header and a source: the header unit, and the source's text.
    let (code, out, err) = kiln_stdout(&d, &["-fmodule-header", "hm.h", "src.cpp"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert_eq!(out, plain);
    assert!(std::fs::read(d.join("hm.pcm")).unwrap().starts_with(b"KILNBMI\0"));
    let o = kiln(&d, &["-fmodule-header", "hm.h", "src.cpp", "-o", "zz"]);
    assert_eq!(o.code, 1);
    assert_eq!(
        o.stderr,
        "kiln++: error: cannot specify -o when generating multiple output files\n"
    );
    // A source named as a header by its type is a header unit.
    std::fs::write(d.join("hs.cpp"), "inline int hs() { return 1; }\n").unwrap();
    ok(&d, &["-x", "c++-user-header", "hs.cpp", "-o", "srcH.pcm"]);
    assert!(std::fs::read(d.join("srcH.pcm")).unwrap().starts_with(b"KILNBMI\0"));
    // Unused inputs and options.
    let o = kiln(&d, &["-fmodule-header", "-fmodule-output=q.pcm", "-c", "-S", "src.cpp"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let unused = |a: &str| {
        format!(
            "kiln++: warning: argument unused during compilation: '{a}' \
             [-Wunused-command-line-argument]\n"
        )
    };
    let want = [unused("-fmodule-output=q.pcm"), unused("-c"), unused("-S")].concat();
    assert_eq!(o.stderr, want);
    let o = kiln(&d, &["-fclang-compat=19", "-fmodule-header", "-c", "-S", "src.cpp"]);
    assert_eq!(o.stderr, unused("-S"));
    let o = kiln(&d, &["-fmodule-header", "-fsyntax-only", "src.cpp"]);
    assert_eq!(o.stderr, unused("-fsyntax-only"));
    let o = kiln(&d, &["-fmodule-header", "-fsyntax-only", "hm.h"]);
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    std::fs::write(d.join("cc.o"), b"").unwrap();
    let o = kiln(&d, &["-fmodule-header", "cc.o"]);
    assert_eq!(
        o.stderr,
        "kiln++: warning: cc.o: 'linker' input unused [-Wunused-command-line-argument]\n"
    );
    // `-E` and `-fsyntax-only` end the job before `-c` wherever it is.
    let (code, out, err) = kiln_stdout(&d, &["-E", "-c", "src.cpp"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, plain.as_str(), unused("-c").as_str()));
    let o = kiln(&d, &["-c", "-fsyntax-only", "src.cpp"]);
    assert_eq!(o.stderr, unused("-c"));
    assert!(!d.join("src.o").exists());
}

/// WP-2111 (spec/pp.md "Preprocessing record", inclusions): a header-unit
/// import read from its module file is an `imported` inclusion row with
/// the file found, and (WP-2113) the record is complete; the module file's
/// copy of the header that kiln replays is that row's instance. Built from
/// its source the import is an `entered` row.
#[test]
fn pp_record_header_unit_import() {
    let d = scratch("pp-record-hu");
    std::fs::write(d.join("h.h"), "#ifndef H_H\n#define H_H\n#define HV 7\n#endif\n").unwrap();
    std::fs::write(d.join("u.cpp"), "import \"h.h\";\nint v = HV;\n").unwrap();
    ok(&d, &["-fmodule-header", "h.h"]);
    let dump = |args: &[&str]| {
        let (code, out, err) = kiln_stdout(&d, args);
        assert_eq!((code, err.as_str()), (0, ""), "{out}");
        out
    };
    let out = dump(&["-fsyntax-only", "-fkiln-dump-pp-record", "-fmodule-file=h.pcm", "u.cpp"]);
    let inc: Vec<_> = out.lines().filter(|l| l.starts_with("inc ")).collect();
    let row = "inc u.cpp:0 header-import \"h.h\" name u.cpp:7..u.cpp:12";
    assert_eq!(inc, [format!("{row} imported file h.h ctx i1")], "{out}");
    assert!(
        out.contains(
            "\ncond h.h:0 ifndef taken guard cond h.h:7..h.h:11 group h.h:11..h.h:37 in i1\n"
        ),
        "{out}"
    );
    // WP-2113: the replay is recorded and the exports keep the unit's
    // keys, so the import is complete.
    assert!(out.ends_with("\nrecord complete\n"), "{out}");
    let out = dump(&["-fsyntax-only", "-fkiln-dump-pp-record", "u.cpp"]);
    assert!(out.contains(&format!("{row} entered file h.h ctx i1\n")), "{out}");
}

/// WP-3784: `bmi_image/friend.rs` mirrors `validate_friend`'s `declared_here`
/// invariant: prior-declared `friend void f()`, `template<class T> friend void g(T)`,
/// and `friend struct A` still produce a declaration image, while an external
/// function template specialization (`friend void g<>(S)`, which `validate_friend`
/// already rejected with `an internal image inconsistency` on `main`) falls back
/// cleanly with `a friend targeting a declaration outside the class`.
#[test]
fn image_friend_prior_decls_carried_and_external_spec_clean_fallback() {
    let d = scratch("image-friend-fn-spec");
    std::fs::write(
        d.join("m_carried.cppm"),
        "export module m_friend_carried;\n\
         export void f();\n\
         export template<class T> void g(T);\n\
         export struct A {};\n\
         export struct S {\n\
           friend void f();\n\
           template<class T> friend void g(T);\n\
           friend struct A;\n\
         };\n",
    )
    .unwrap();
    let ok_img = kiln(
        &d,
        &["-std=c++20", "-v", "-fkiln-bmi-image", "--precompile", "m_carried.cppm", "-o", "mc.pcm"],
    );
    assert_eq!(ok_img.code, 0, "{}", ok_img.stderr);
    assert!(
        ok_img.stderr.contains("with a declaration image of "),
        "expected declaration image for carried friends:\n{}",
        ok_img.stderr
    );

    std::fs::write(
        d.join("m_spec.cppm"),
        "export module m_friend_spec;\n\
         export struct S;\n\
         export template<class T> void g(T);\n\
         export struct S {\n\
           friend void g<>(S);\n\
         private:\n\
           int secret = 42;\n\
         };\n\
         export template<class T> void g(T s) { (void)s.secret; }\n",
    )
    .unwrap();
    let spec_img = kiln(
        &d,
        &["-std=c++20", "-v", "-fkiln-bmi-image", "--precompile", "m_spec.cppm", "-o", "ms.pcm"],
    );
    assert_eq!(spec_img.code, 0, "{}", spec_img.stderr);
    assert!(
        spec_img.stderr.contains("a friend targeting a declaration outside the class"),
        "expected clean fallback reason (not internal inconsistency):\n{}",
        spec_img.stderr
    );
    assert!(
        !spec_img.stderr.contains("internal image inconsistency"),
        "unexpected internal inconsistency:\n{}",
        spec_img.stderr
    );
    std::fs::write(d.join("u.cpp"), "import m_friend_spec;\nvoid use() { S s; g(s); }\n").unwrap();
    let u =
        kiln(&d, &["-std=c++20", "-fsyntax-only", "-fmodule-file=m_friend_spec=ms.pcm", "u.cpp"]);
    assert_eq!(u.code, 0, "{}", u.stderr);
}

/// Verifies `decl_file_range` verdicts on the HIGH-A repro module declarations
/// (WP-3875) across compilation modes.
fn assert_repro_decl_file_ranges(label: &str, dir: &Path, args: &[String]) {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::decl_extents::FileRangeError;
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    let res = run_front_end("kiln++", args, opts, |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        assert_eq!(ast.decl_extents.verify_namespace_defs(ast), Ok(()), "{label}");
        let find = |name: &str, kind: DeclKind| {
            ast.decls
                .ids()
                .find(|&id| {
                    let n = ast.decls.get(id);
                    n.kind() == kind
                        && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
                })
                .unwrap_or_else(|| panic!("{label}: missing {kind:?} '{name}'"))
        };
        assert_eq!(
            ast.decl_file_range(find("S", DeclKind::CXXRecord), sm),
            Err(FileRangeError::SpansFiles),
            "{label}: S has interior #include sa.h"
        );
        assert_eq!(
            ast.decl_file_range(find("h", DeclKind::Function), sm),
            Err(FileRangeError::SpansFiles),
            "{label}: h has interior #include sa.h"
        );
        let ns = find("N", DeclKind::Namespace);
        // WP-4533: empty specifiers still mark their position in both
        // the source and the imported namespace opening.
        let ns_def = ast.namespace_def(ns).unwrap();
        assert!(ns_def.has_attrs && ns_def.attrs_before_name && ns_def.attrs_after_name, "{label}");
        assert_eq!(
            ast.decl_file_range(ns, sm),
            Err(FileRangeError::SpansFiles),
            "{label}: N has interior #include sa.h"
        );
        assert_eq!(
            ast.decl_file_range(find("emb", DeclKind::Var), sm),
            Err(FileRangeError::SpansFiles),
            "{label}: emb has interior #embed"
        );
        assert_eq!(
            ast.decl_file_range(find("cross_m", DeclKind::Var), sm),
            Err(FileRangeError::MacroSpansFiles),
            "{label}: cross_m has cross-file macro"
        );
        let ok_s = ast
            .decl_file_range(find("OkStruct", DeclKind::CXXRecord), sm)
            .unwrap_or_else(|e| panic!("{label}: OkStruct should be Ok, got {e:?}"));
        assert_eq!(ok_s.text(sm), Some("export struct OkStruct { int x; };"), "{label}");
        let ok_f = ast
            .decl_file_range(find("ok_fn", DeclKind::Function), sm)
            .unwrap_or_else(|e| panic!("{label}: ok_fn should be Ok, got {e:?}"));
        assert_eq!(ok_f.text(sm), Some("export int ok_fn() { return 2; }"), "{label}");
        true
    })
    .unwrap();
    assert_eq!((res.value, res.errors), (Some(true), 0), "{label}: {:?}", res.first_error);
}

/// WP-3875 (HIGH-A): declarations imported via `-fkiln-bmi-image` preserve the
/// exporting unit's exact `decl_file_range` verdicts even when an interior
/// `#include`, `#embed`, or cross-file macro leaves no source-manager record in
/// the importer, matching both the module's own compilation and replay mode
/// (and surviving transitive module re-exports).
#[test]
fn image_decl_file_range_preserves_interior_errors_and_ok_controls() {
    let dir = scratch("decl-file-range-image");
    std::fs::write(dir.join("sa.h"), "static_assert(true);\n").unwrap();
    std::fs::write(dir.join("bytes.bin"), "ABCD").unwrap();
    std::fs::write(dir.join("open_m.h"), "F(\n").unwrap();
    let p_src = "export module p;\n\
                 #define F(x) x\n\
                 export struct S { int a;\n\
                 #include \"sa.h\"\n\
                 };\n\
                 export int h() {\n\
                 #include \"sa.h\"\n\
                 return 1; }\n\
                 export namespace [[]] N [[]] {\n\
                 #include \"sa.h\"\n\
                 int n_val = 1;\n\
                 }\n\
                 export inline constexpr unsigned char emb[] = {\n\
                 #embed \"bytes.bin\"\n\
                 };\n\
                 export int cross_m =\n\
                 #include \"open_m.h\"\n\
                 3);\n\
                 export struct OkStruct { int x; };\n\
                 export int ok_fn() { return 2; }\n";
    std::fs::write(dir.join("p.cppm"), p_src).unwrap();
    std::fs::write(
        dir.join("q.cppm"),
        "export module q;\nexport import p;\nexport int q_ok() { return ok_fn(); }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("usep.cpp"),
        "import p;\n\
         int use() { S s{1}; OkStruct o{2}; return s.a + h() + o.x + ok_fn() + N::n_val + emb[0] + cross_m; }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("useq.cpp"),
        "import q;\n\
         int use() { S s{1}; OkStruct o{2}; return s.a + h() + o.x + ok_fn() + q_ok() + N::n_val + emb[0] + cross_m; }\n",
    )
    .unwrap();

    let run_ext = |extra: &[&str]| {
        let mut args = vec!["-std=c++26", "-fkiln-decl-extents"];
        args.extend_from_slice(extra);
        let out = kiln(&dir, &args);
        assert_eq!(out.code, 0, "{args:?}:\n{}", out.stderr);
        out.stderr
    };

    // 1. Precompile `p.cppm` and transitive re-exporter `q.cppm` with declaration images.
    let err_p = run_ext(&["-v", "-fkiln-bmi-image", "--precompile", "p.cppm", "-o", "p.pcm"]);
    assert!(err_p.contains("with a declaration image of "), "{err_p}");

    let err_q = run_ext(&[
        "-v",
        "-fkiln-bmi-image",
        "-fmodule-file=p=p.pcm",
        "--precompile",
        "q.cppm",
        "-o",
        "q.pcm",
    ]);
    assert!(err_q.contains("imported 'p' from its declaration image"), "{err_q}");
    assert!(err_q.contains("with a declaration image of "), "{err_q}");

    // 2. Verify `-fkiln-dump-decl-extents` runs cleanly in both BMI image and replay modes.
    let err_dump = run_ext(&[
        "-v",
        "-fsyntax-only",
        "-fkiln-dump-decl-extents",
        "-fkiln-bmi-image",
        "-fmodule-file=p=p.pcm",
        "usep.cpp",
    ]);
    assert!(err_dump.contains("imported 'p' from its declaration image"), "{err_dump}");
    let _ = run_ext(&[
        "-fsyntax-only",
        "-fkiln-dump-decl-extents",
        "-fmodule-file=p=p.pcm",
        "usep.cpp",
    ]);

    // 3. Assert exact agreement across module compilation, BMI image, replay, and transitive image.
    let mod_src = dir.join("p.cppm").to_str().unwrap().to_owned();
    let direct_user = dir.join("usep.cpp").to_str().unwrap().to_owned();
    let transitive_user = dir.join("useq.cpp").to_str().unwrap().to_owned();
    let p_flag = format!("-fmodule-file=p={}", dir.join("p.pcm").to_str().unwrap());
    let q_flag = format!("-fmodule-file=q={}", dir.join("q.pcm").to_str().unwrap());
    let base = |extra: &[&str]| -> Vec<String> {
        let mut out: Vec<String> =
            ["-std=c++26", "-fsyntax-only", "-fkiln-decl-extents"].map(str::to_owned).to_vec();
        out.extend(extra.iter().map(|&s| s.to_owned()));
        out
    };
    assert_repro_decl_file_ranges("module-own", &dir, &base(&["-x", "c++-module", &mod_src]));
    assert_repro_decl_file_ranges(
        "bmi-image",
        &dir,
        &base(&["-fkiln-bmi-image", &p_flag, &direct_user]),
    );
    assert_repro_decl_file_ranges("replay", &dir, &base(&[&p_flag, &direct_user]));
    assert_repro_decl_file_ranges(
        "transitive-bmi-image",
        &dir,
        &base(&["-fkiln-bmi-image", &p_flag, &q_flag, &transitive_user]),
    );
}

/// WP-3875: `DeclExtents::span_file_range` on a span from a
/// BMI-image-imported declaration must not compute from partial import-side
/// source records.
#[test]
fn image_span_file_range_rejects_partial_records() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::decl_extents::{DeclExtents, FileRangeError};
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let dir = scratch("span-file-range-image-h1");
    std::fs::write(dir.join("sa.h"), "static_assert(true);\n").unwrap();
    std::fs::write(
        dir.join("p.cppm"),
        "export module p;\n\
         export struct S { int a;\n\
         #include \"sa.h\"\n\
         };\n\
         export struct OkStruct { int x; };\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("usep.cpp"),
        "import p;\nint use() { S s{1}; OkStruct o{2}; return s.a + o.x; }\n",
    )
    .unwrap();

    let out = kiln(
        &dir,
        &[
            "-std=c++26",
            "-v",
            "-fkiln-decl-extents",
            "-fkiln-bmi-image",
            "--precompile",
            "p.cppm",
            "-o",
            "p.pcm",
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.contains("with a declaration image of "), "{}", out.stderr);

    let p_flag = format!("-fmodule-file=p={}", dir.join("p.pcm").to_str().unwrap());
    let usep = dir.join("usep.cpp").to_str().unwrap().to_owned();
    let args: Vec<String> =
        ["-std=c++26", "-fsyntax-only", "-fkiln-decl-extents", "-fkiln-bmi-image", &p_flag, &usep]
            .map(str::to_owned)
            .to_vec();

    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.clone());
    let res = run_front_end("kiln++", &args, opts, |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let find = |name: &str, kind: DeclKind| {
            ast.decls
                .ids()
                .find(|&id| {
                    let n = ast.decls.get(id);
                    n.kind() == kind
                        && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
                })
                .unwrap_or_else(|| panic!("missing {kind:?} '{name}'"))
        };
        let s = find("S", DeclKind::CXXRecord);
        let ok_s = find("OkStruct", DeclKind::CXXRecord);
        let use_fn = find("use", DeclKind::Function);
        assert_eq!(ast.decl_file_range(s, sm), Err(FileRangeError::SpansFiles));
        assert!(ast.decl_file_range(ok_s, sm).is_ok());

        let s_full = ast.decl_extents.get(s).expect("S extent").full;
        assert_eq!(
            DeclExtents::span_file_range(s_full, sm),
            Err(FileRangeError::Imported),
            "span_file_range(S.full) must reject partial image records"
        );

        let ok_full = ast.decl_extents.get(ok_s).expect("OkStruct extent").full;
        assert_eq!(
            DeclExtents::span_file_range(ok_full, sm),
            Err(FileRangeError::Imported),
            "span_file_range(OkStruct.full) must reject partial image records"
        );

        // Local declaration in the importer TU itself must still succeed.
        let use_full = ast.decl_extents.get(use_fn).expect("use extent").full;
        assert!(DeclExtents::span_file_range(use_full, sm).is_ok());
        true
    })
    .unwrap();
    assert_eq!((res.value, res.errors), (Some(true), 0), "{:?}", res.first_error);
}

fn assert_stale_module_file_ranges(
    label: &str,
    dir: &Path,
    p_flag: &str,
    usep: &str,
    bmi_image: bool,
    expect_header_ok: bool,
    expect_module_ok: bool,
) {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::decl_extents::{DeclExtents, FileRangeError};
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let mut args =
        vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned(), "-fkiln-decl-extents".to_owned()];
    if bmi_image {
        args.push("-fkiln-bmi-image".to_owned());
    }
    args.push(p_flag.to_owned());
    args.push(usep.to_owned());
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    let res = run_front_end("kiln++", &args, opts, |fe| {
        let ast = fe.ast;
        let sm = fe.sm;
        let find = |name: &str, kind: DeclKind| {
            ast.decls
                .ids()
                .find(|&id| {
                    let n = ast.decls.get(id);
                    n.kind() == kind
                        && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
                })
                .unwrap_or_else(|| panic!("{label}: missing {kind:?} '{name}'"))
        };
        let check_one = |name: &str, expected_text: &str, expect_ok: bool| {
            let d = find(name, DeclKind::CXXRecord);
            let res = ast.decl_file_range(d, sm);
            if expect_ok {
                let r = res.unwrap_or_else(|e| panic!("{label}: {name} expected Ok, got {e:?}"));
                assert_eq!(r.text(sm), Some(expected_text), "{label}");
            } else {
                assert_eq!(res, Err(FileRangeError::StaleFile), "{label}: {name}");
                if !bmi_image {
                    let full = ast.decl_extents.get(d).expect("decl extent").full;
                    assert_eq!(
                        DeclExtents::span_file_range(full, sm),
                        Err(FileRangeError::StaleFile),
                        "{label}: span_file_range({name}.full)"
                    );
                }
            }
        };
        check_one("InH", "export struct InH { int h_val; };", expect_header_ok);
        check_one("OkStruct", "export struct OkStruct { int x; };", expect_module_ok);
        true
    })
    .unwrap();
    assert_eq!((res.value, res.errors), (Some(true), 0), "{label}: {:?}", res.first_error);
}

/// WP-3875: stale, modified (same-length or different-length), or
/// deleted module source files must not return `Ok` file ranges over stale bytes.
#[test]
fn stale_module_files_do_not_return_ok_file_ranges() {
    let dir = scratch("stale-module-file-range-m1");
    let orig_h = "export struct InH { int h_val; };\n";
    let orig_p = "export module p;\n#include \"h.h\"\nexport struct OkStruct { int x; };\n";
    let same_len_h = "/* modified header same len!! */ \n";
    let same_len_p = "/* modified module main file with the exact same byte length!!! */\n";
    assert_eq!(orig_h.len(), same_len_h.len());
    assert_eq!(orig_p.len(), same_len_p.len());

    std::fs::write(dir.join("h.h"), orig_h).unwrap();
    std::fs::write(dir.join("p.cppm"), orig_p).unwrap();
    std::fs::write(
        dir.join("usep.cpp"),
        "import p;\nint use() { InH a{1}; OkStruct b{2}; return a.h_val + b.x; }\n",
    )
    .unwrap();

    let out = kiln(
        &dir,
        &[
            "-std=c++26",
            "-v",
            "-fkiln-decl-extents",
            "-fkiln-bmi-image",
            "--precompile",
            "p.cppm",
            "-o",
            "p.pcm",
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.contains("with a declaration image of "), "{}", out.stderr);

    let p_flag = format!("-fmodule-file=p={}", dir.join("p.pcm").to_str().unwrap());
    let usep = dir.join("usep.cpp").to_str().unwrap().to_owned();
    let check = |label: &str, bmi_image: bool, expect_header_ok: bool, expect_module_ok: bool| {
        assert_stale_module_file_ranges(
            label,
            &dir,
            &p_flag,
            &usep,
            bmi_image,
            expect_header_ok,
            expect_module_ok,
        );
    };

    // Baseline: untouched files on disk succeed in both modes.
    check("fresh-image", true, true, true);
    check("fresh-replay", false, true, true);

    // 1. Rewrite h.h with DIFFERENT bytes of the EXACT SAME LENGTH.
    std::fs::write(dir.join("h.h"), same_len_h).unwrap();
    check("stale-h-same-len-image", true, false, true);
    check("stale-h-same-len-replay", false, false, true);

    // 2. Restore h.h, rewrite p.cppm with DIFFERENT bytes of the EXACT SAME LENGTH.
    std::fs::write(dir.join("h.h"), orig_h).unwrap();
    std::fs::write(dir.join("p.cppm"), same_len_p).unwrap();
    check("stale-p-same-len-image", true, true, false);
    check("stale-p-same-len-replay", false, true, false);

    // 3. Different length on h.h and p.cppm.
    std::fs::write(dir.join("h.h"), "// shorter\n").unwrap();
    std::fs::write(dir.join("p.cppm"), "// shorter\n").unwrap();
    check("stale-diff-len-image", true, false, false);
    check("stale-diff-len-replay", false, false, false);

    // 4. Deleted h.h and p.cppm.
    std::fs::remove_file(dir.join("h.h")).unwrap();
    std::fs::remove_file(dir.join("p.cppm")).unwrap();
    check("deleted-image", true, false, false);
    check("deleted-replay", false, false, false);
}

/// WP-3875: an imported BMI-image buffer whose `file_name` is exporter-relative
/// (`p.cppm`, `./h.h`) must not return `Ok` when the importer runs in another
/// working directory where `work_dir().join(file_name)` names a different file
/// (including same-length decoys).
#[test]
fn image_cross_dir_decoy_buffers_do_not_return_ok_file_ranges() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::decl_extents::{DeclExtents, FileRangeError};
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let root = scratch("cross-dir-image-decoy-r4");
    let dir_a = root.join("a");
    let dir_b = root.join("b");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let orig_h = "export struct InH { int h; };\n";
    let orig_p = "export module p;\n#include \"h.h\"\nexport struct OkStruct { int x; };\n";
    let decoy_h = "/* decoy header in dir b!! */\n";
    let decoy_p = "/* decoy module main file in directory b with exact same bytes! */\n";
    assert_eq!(orig_h.len(), decoy_h.len());
    assert_eq!(orig_p.len(), decoy_p.len());

    let use_src = "import p;\nint f() { OkStruct o{1}; InH i{2}; return o.x + i.h; }\n";
    std::fs::write(dir_a.join("h.h"), orig_h).unwrap();
    std::fs::write(dir_a.join("p.cppm"), orig_p).unwrap();
    std::fs::write(dir_a.join("u_a.cpp"), use_src).unwrap();

    std::fs::write(dir_b.join("h.h"), decoy_h).unwrap();
    std::fs::write(dir_b.join("p.cppm"), decoy_p).unwrap();
    std::fs::write(dir_b.join("u.cpp"), use_src).unwrap();

    let out = kiln(
        &dir_a,
        &[
            "-std=c++26",
            "-v",
            "-fkiln-decl-extents",
            "-fkiln-bmi-image",
            "--precompile",
            "p.cppm",
            "-o",
            "p.pcm",
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.contains("with a declaration image of "), "{}", out.stderr);

    let find = |ast: &kiln_ast::Ast, name: &str| {
        ast.decls
            .ids()
            .find(|&id| {
                let n = ast.decls.get(id);
                n.kind() == DeclKind::CXXRecord
                    && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
            })
            .unwrap_or_else(|| panic!("missing CXXRecord '{name}'"))
    };

    // Query from `b/` with decoys: neither `decl_file_range` nor `span_file_range`
    // may return `Ok` for `OkStruct` or `InH`.
    let args_b: Vec<String> = [
        "-std=c++26",
        "-fsyntax-only",
        "-fkiln-decl-extents",
        "-fkiln-bmi-image",
        "-fmodule-file=p=../a/p.pcm",
        "u.cpp",
    ]
    .map(str::to_owned)
    .to_vec();
    let mut opts_b = FrontEndOptions::default();
    opts_b.working_directory = Some(dir_b.clone());
    let res_b = run_front_end("kiln++", &args_b, opts_b, |fe| {
        let (ast, sm) = (fe.ast, fe.sm);
        for name in ["OkStruct", "InH"] {
            let d = find(ast, name);
            assert_eq!(
                ast.decl_file_range(d, sm),
                Err(FileRangeError::StaleFile),
                "dir b: decl_file_range({name}) must reject decoy/path-mismatched buffer"
            );
            let full = ast.decl_extents.get(d).expect("decl extent").full;
            assert_eq!(
                DeclExtents::span_file_range(full, sm),
                Err(FileRangeError::Imported),
                "dir b: span_file_range({name}.full) must reject partial image records"
            );
        }
        true
    })
    .unwrap();
    assert_eq!((res_b.value, res_b.errors), (Some(true), 0), "{:?}", res_b.first_error);

    // Positive control: querying from `a/` with untouched files still returns `Ok`.
    let args_a: Vec<String> = [
        "-std=c++26",
        "-fsyntax-only",
        "-fkiln-decl-extents",
        "-fkiln-bmi-image",
        "-fmodule-file=p=p.pcm",
        "u_a.cpp",
    ]
    .map(str::to_owned)
    .to_vec();
    let mut opts_a = FrontEndOptions::default();
    opts_a.working_directory = Some(dir_a.clone());
    let res_a = run_front_end("kiln++", &args_a, opts_a, |fe| {
        let (ast, sm) = (fe.ast, fe.sm);
        let ok_r = ast.decl_file_range(find(ast, "OkStruct"), sm).expect("dir a OkStruct");
        assert_eq!(ok_r.text(sm), Some("export struct OkStruct { int x; };"));
        let inh_r = ast.decl_file_range(find(ast, "InH"), sm).expect("dir a InH");
        assert_eq!(inh_r.text(sm), Some("export struct InH { int h; };"));
        true
    })
    .unwrap();
    assert_eq!((res_a.value, res_a.errors), (Some(true), 0), "{:?}", res_a.first_error);
}

/// WP-3875: in replay mode, a byte-identical copy in the importer's working
/// directory must not satisfy disk verification for a module built in another
/// directory, whether the exporter's original file is untouched, edited
/// (same-length), or deleted.
#[test]
fn replay_cross_dir_identical_copy_does_not_return_ok_file_ranges() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::decl_extents::{DeclExtents, FileRangeError};
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    let root = scratch("cross-dir-replay-copy-r4");
    let dir_a = root.join("a");
    let dir_b = root.join("b");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let orig_p = "export module p;\nexport struct OkStruct { int x; };\n";
    let edited_p = "export module p;\nexport struct OkStruct { int y; };\n";
    assert_eq!(orig_p.len(), edited_p.len());
    let use_src = "import p;\nint f() { OkStruct o{1}; return o.x; }\n";

    std::fs::write(dir_a.join("p.cppm"), orig_p).unwrap();
    std::fs::write(dir_a.join("u_a.cpp"), use_src).unwrap();
    std::fs::write(dir_b.join("p.cppm"), orig_p).unwrap();
    std::fs::write(dir_b.join("u.cpp"), use_src).unwrap();

    // Precompile from `a/` with NO image flag (kind-1 capsule).
    let out = kiln(
        &dir_a,
        &["-std=c++26", "-fkiln-decl-extents", "--precompile", "p.cppm", "-o", "p.pcm"],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);

    let find = |ast: &kiln_ast::Ast, name: &str| {
        ast.decls
            .ids()
            .find(|&id| {
                let n = ast.decls.get(id);
                n.kind() == DeclKind::CXXRecord
                    && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
            })
            .unwrap_or_else(|| panic!("missing CXXRecord '{name}'"))
    };

    let check_replay = |label: &str, work_dir: &Path, p_flag: &str, src: &str, expect_ok: bool| {
        let args: Vec<String> = ["-std=c++26", "-fsyntax-only", "-fkiln-decl-extents", p_flag, src]
            .map(str::to_owned)
            .to_vec();
        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(work_dir.to_path_buf());
        let res = run_front_end("kiln++", &args, opts, |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let d = find(ast, "OkStruct");
            let full = ast.decl_extents.get(d).expect("OkStruct extent").full;
            if expect_ok {
                let r = ast.decl_file_range(d, sm).unwrap_or_else(|e| panic!("{label}: {e:?}"));
                assert_eq!(r.text(sm), Some("export struct OkStruct { int x; };"), "{label}");
                let sr = DeclExtents::span_file_range(full, sm)
                    .unwrap_or_else(|e| panic!("{label} span: {e:?}"));
                assert_eq!(sr.text(sm), Some("export struct OkStruct { int x; };"), "{label}");
            } else {
                assert_eq!(
                    ast.decl_file_range(d, sm),
                    Err(FileRangeError::StaleFile),
                    "{label}: decl_file_range(OkStruct) must not return Ok"
                );
                assert_eq!(
                    DeclExtents::span_file_range(full, sm),
                    Err(FileRangeError::StaleFile),
                    "{label}: span_file_range(OkStruct.full) must not return Ok"
                );
            }
            true
        })
        .unwrap();
        assert_eq!((res.value, res.errors), (Some(true), 0), "{label}: {:?}", res.first_error);
    };

    // 0. Positive control: replay from `a/` with untouched `a/p.cppm` succeeds.
    check_replay("same-dir-fresh", &dir_a, "-fmodule-file=p=p.pcm", "u_a.cpp", true);

    // 1. From `b/` with byte-identical copy in `b/p.cppm` while `a/p.cppm` is untouched.
    check_replay("cross-dir-untouched-a", &dir_b, "-fmodule-file=p=../a/p.pcm", "u.cpp", false);

    // 2. Edit `a/p.cppm` (same length: `x` -> `y`), replay from `b/`.
    std::fs::write(dir_a.join("p.cppm"), edited_p).unwrap();
    check_replay("cross-dir-edited-a", &dir_b, "-fmodule-file=p=../a/p.pcm", "u.cpp", false);

    // 3. Delete `a/p.cppm`, replay from `b/`.
    std::fs::remove_file(dir_a.join("p.cppm")).unwrap();
    check_replay("cross-dir-deleted-a", &dir_b, "-fmodule-file=p=../a/p.pcm", "u.cpp", false);
}

/// Helper: extract sorted `(linkage_prefix, symbol_name)` pairs for all
/// defined `_Z...` functions in LLVM IR text (ignoring attribute groups and
/// parameter spellings).
fn ir_defined_symbols(ir: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in ir.lines() {
        let Some(rest) = line.strip_prefix("define ") else { continue };
        let Some(at) = rest.find('@') else { continue };
        let prefix = rest[..at].trim().to_owned();
        let sym_part = &rest[at + 1..];
        let sym = if let Some(quoted) = sym_part.strip_prefix('"') {
            quoted.split('"').next().unwrap_or("")
        } else {
            sym_part.split('(').next().unwrap_or("")
        };
        if sym.starts_with("_Z") {
            out.push((prefix, sym.to_owned()));
        }
    }
    out.sort();
    out.dedup();
    out
}

const WP4117_BMI_MODES: &[(&str, &[&str])] = &[
    ("k1", &["-fkiln-bmi-kind=1"]),
    ("k2cap", &["-fkiln-bmi-kind=2", "-fno-kiln-bmi-image"]),
    ("k2img", &["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
];

const WP4117_MAT_SRC: &str = "\
export module matrix;
export int side();
export template<class T> int type_tag() { return sizeof(T); }
export template<class T> int mod_ftd(int x = [] { return side(); }()) { return x; }

export struct C {
  auto m_noninline() {
    auto a = [] { return 1; };
    auto b = [] { return 2; };
    auto c = [] { return 3; };
    (void)a; (void)b;
    return c;
  }
  inline int m_inline() {
    auto a = [] { return side(); };
    auto b = [] { return side() + 1; };
    auto c = [](int x) { return x + side(); };
    return a() + b() + c(3);
  }
  int m_body_noninline() {
    auto a = [] { return side(); };
    auto b = [] { return side() + 1; };
    auto c = [](int x) { return x + side(); };
    return a() + b() + c(3);
  }
  int n1 = [] { return side(); }() + [] { return side() + 1; }();
  int n2 = [](auto x) { return x + side(); }(5);
  int d_noninline(int x = [] { return side(); }() + [] { return side() + 1; }(),
                  int y = [] { return side() + 2; }()) {
    return x + y;
  }
  inline int d_inline(int x = [] { return side(); }() + [] { return side() + 1; }(),
                      int y = [] { return side() + 2; }()) {
    return x + y;
  }
  static inline auto sm_inl = [] { return side(); };
  static inline int sm_inl_multi = [] { return side(); }() + [] { return side() + 1; }();
  static int sm_noninl;
  auto gen_noninline() {
    return [](auto x, auto y) { return x + y; };
  }
  inline auto gen_inline() {
    return []<class T>(T x) { return x + 1; };
  }
  struct Inner {
    auto im() { return [] { return side(); }; }
    inline auto im_inl() { return [] { return side(); }; }
    int in_nsdmi = [] { return side(); }();
    int in_d(int x = [] { return side(); }()) { return x; }
    static inline auto in_sv = [] { return side(); };
    struct Deep {
      auto dm() { return [] { return side(); }; }
    };
  };
};
int C::sm_noninl = [] { return side(); }();
export inline auto ns_inl_var = [] { return side(); };
export auto ns_noninl_var = [] { return side(); };
export int ns_noninl_int = [] { return side(); }();

static int stat_fn() { return [] { return side(); }(); }
namespace {
  struct AnonS {
    int noninl_f() { return [] { return side(); }(); }
  };
}
export int use_internal() { return stat_fn() + AnonS{}.noninl_f(); }
";

const WP4117_USE_SRC: &str = "\
import matrix;
using MRet = decltype(C{}.m_noninline());
using SVar = decltype(C::sm_inl);
using NVar = decltype(ns_noninl_var);
int local_u() { return [] { return 1; }(); }
int call_imp() {
  C c;
  return local_u() + mod_ftd<int>()
       + c.m_noninline()() + c.m_inline() + c.m_body_noninline()
       + c.n1 + c.n2 + c.d_noninline() + c.d_inline()
       + C::sm_inl() + C::sm_inl_multi + C::sm_noninl
       + c.gen_noninline()(1, 2) + c.gen_inline()(3)
       + C::Inner{}.im()() + C::Inner{}.im_inl()() + C::Inner{}.in_nsdmi
       + C::Inner{}.in_d() + C::Inner::in_sv() + C::Inner::Deep{}.dm()()
       + ns_inl_var() + ns_noninl_var() + ns_noninl_int
       + type_tag<MRet>() + type_tag<SVar>() + type_tag<NVar>();
}
";

const WP4117_EXPECTED_IMPORTER_LINKONCE: &[&str] = &[
    "_ZZW6matrix7mod_ftdIiEiiENKUlvE_clEv",
    "_ZZNW6matrix1C11m_noninlineEvENKUlvE1_clEv",
    "_ZZNW6matrix1C8m_inlineEvENKUlvE_clEv",
    "_ZZNW6matrix1C8m_inlineEvENKUlvE0_clEv",
    "_ZZNW6matrix1C8m_inlineEvENKUliE_clEi",
    "_ZNKW6matrix1C2n1MUlvE_clEv",
    "_ZNKW6matrix1C2n1MUlvE0_clEv",
    "_ZNKW6matrix1C2n2MUlT_E_clIiEEDaS2_",
    "_ZZNW6matrix1C11d_noninlineEiiEd0_NKUlvE_clEv",
    "_ZZNW6matrix1C11d_noninlineEiiEd0_NKUlvE0_clEv",
    "_ZZNW6matrix1C11d_noninlineEiiEd_NKUlvE_clEv",
    "_ZZNW6matrix1C8d_inlineEiiEd0_NKUlvE_clEv",
    "_ZZNW6matrix1C8d_inlineEiiEd0_NKUlvE0_clEv",
    "_ZZNW6matrix1C8d_inlineEiiEd_NKUlvE_clEv",
    "_ZNKW6matrix1C6sm_inlMUlvE_clEv",
    "_ZNKW6matrix1C12sm_inl_multiMUlvE_clEv",
    "_ZNKW6matrix1C12sm_inl_multiMUlvE0_clEv",
    "_ZZNW6matrix1C13gen_noninlineEvENKUlT_T0_E_clIiiEEDaS1_S2_",
    "_ZZNW6matrix1C10gen_inlineEvENKUlTyT_E_clIiEEDaS1_",
    "_ZZNW6matrix1C5Inner2imEvENKUlvE_clEv",
    "_ZZNW6matrix1C5Inner6im_inlEvENKUlvE_clEv",
    "_ZNKW6matrix1C5Inner8in_nsdmiMUlvE_clEv",
    "_ZZNW6matrix1C5Inner4in_dEiEd_NKUlvE_clEv",
    "_ZNKW6matrix1C5Inner5in_svMUlvE_clEv",
    "_ZZNW6matrix1C5Inner4Deep2dmEvENKUlvE_clEv",
    "_ZNKW6matrix10ns_inl_varMUlvE_clEv",
    "_ZNKW6matrix13ns_noninl_varMUlvE_clEv",
    "_ZW6matrix8type_tagIZNS_1C11m_noninlineEvEUlvE1_Eiv",
    "_ZW6matrix8type_tagINS_1C6sm_inlMUlvE_EEiv",
    "_ZW6matrix8type_tagINS_13ns_noninl_varMUlvE_EEiv",
];

/// WP-4117: exact `NC2` / `NC3` repro across interface and all three BMI
/// import modes (`kind=1`, `kind=2` capsule, `kind=2` declaration image),
/// plus `-fclang-compat=19` preserving clang 19's `$_0` numbering.
#[test]
fn wp4117_nc2_nc3_all_bmi_modes() {
    let d = scratch("wp4117-nc2-nc3");
    let m2_src = "\
export module m2;
template<class F, class... A> constexpr int call(F f, A... a) { return f(a...); }
export struct NC2 { auto m() { return [] { return 42; }; } };
export struct NC3 { auto m() noexcept(noexcept(call([]{ return 1; }))) { return [] { return 42; }; } };
export int use_iface() { return NC2{}.m()() + NC3{}.m()(); }
";
    let u2_src = "import m2;\nint entry() { return NC2{}.m()() + NC3{}.m()(); }\n";
    std::fs::write(d.join("m2.cppm"), m2_src).unwrap();
    std::fs::write(d.join("u2.cpp"), u2_src).unwrap();

    ok(&d, &["-std=c++23", "-S", "-emit-llvm", "m2.cppm", "-o", "m2_iface.ll"]);
    let m2_iface_ir = std::fs::read_to_string(d.join("m2_iface.ll")).unwrap();
    let iface_nc2 = m2_iface_ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains("NC21mEvENK"))
        .expect("NC2::m lambda in interface");
    assert!(
        iface_nc2.contains("linkonce_odr") && iface_nc2.contains("@_ZZNW2m23NC21mEvENKUlvE_clEv("),
        "unexpected NC2 interface IR:\n{iface_nc2}"
    );
    let iface_nc3_sym = ir_defined_symbols(&m2_iface_ir)
        .into_iter()
        .find(|(_, s)| s.contains("NC31mEvENK"))
        .expect("NC3::m lambda in interface");
    assert!(
        iface_nc3_sym.0.contains("linkonce_odr") && iface_nc3_sym.1.contains("UlvE"),
        "unexpected NC3 interface symbol: {iface_nc3_sym:?}"
    );

    for &(tag, flags) in WP4117_BMI_MODES {
        let pcm = format!("m2_{tag}.pcm");
        let ll = format!("u2_{tag}.ll");
        let mut pre = vec!["-std=c++23"];
        pre.extend_from_slice(flags);
        pre.extend(["--precompile", "m2.cppm", "-o", &pcm]);
        ok(&d, &pre);
        let mod_arg = format!("-fmodule-file=m2={pcm}");
        ok(&d, &["-std=c++23", "-S", "-emit-llvm", &mod_arg, "u2.cpp", "-o", &ll]);
        let imp_ir = std::fs::read_to_string(d.join(&ll)).unwrap();
        let imp_nc2 = imp_ir
            .lines()
            .find(|l| l.starts_with("define ") && l.contains("NC21mEvENK"))
            .unwrap_or_else(|| panic!("{tag}: missing NC2 lambda:\n{imp_ir}"));
        assert!(
            imp_nc2.contains("linkonce_odr") && imp_nc2.contains("@_ZZNW2m23NC21mEvENKUlvE_clEv("),
            "{tag}: unexpected NC2 importer IR:\n{imp_nc2}"
        );
        let imp_nc3 = ir_defined_symbols(&imp_ir)
            .into_iter()
            .find(|(_, s)| s.contains("NC31mEvENK"))
            .unwrap_or_else(|| panic!("{tag}: missing NC3 lambda:\n{imp_ir}"));
        assert_eq!(imp_nc3.1, iface_nc3_sym.1, "{tag}: NC3 importer/interface mismatch");
        assert!(imp_nc3.0.contains("linkonce_odr"), "{tag}: NC3 linkage: {imp_nc3:?}");
    }

    // `-fclang-compat=19` preserves clang 19's `$_0` internal mangling.
    ok(&d, &["-std=c++23", "-fclang-compat=19", "--precompile", "m2.cppm", "-o", "m2_c19.pcm"]);
    ok(
        &d,
        &[
            "-std=c++23",
            "-fclang-compat=19",
            "-S",
            "-emit-llvm",
            "-fmodule-file=m2=m2_c19.pcm",
            "u2.cpp",
            "-o",
            "u2_c19.ll",
        ],
    );
    let c19_ir = std::fs::read_to_string(d.join("u2_c19.ll")).unwrap();
    assert!(
        c19_ir.contains("define internal") && c19_ir.contains("\"_ZZNW2m23NC21mEvENK3$_0clEv\""),
        "compat=19 should keep $_0:\n{c19_ir}"
    );
}

/// WP-4117: full coverage matrix (inline & non-inline members, NSDMIs,
/// default args, static/namespace inline & non-inline vars, nested classes,
/// multiple numbered lambdas, generic lambdas, `decltype` as type, template
/// default arg instantiated from non-module importer, internal negative
/// controls) across all three BMI import modes.
#[test]
fn wp4117_module_class_lambda_matrix_all_bmi_modes() {
    let d = scratch("wp4117-matrix");
    std::fs::write(d.join("matrix.cppm"), WP4117_MAT_SRC).unwrap();
    std::fs::write(d.join("use.cpp"), WP4117_USE_SRC).unwrap();

    ok(&d, &["-std=c++23", "-S", "-emit-llvm", "matrix.cppm", "-o", "mat_iface.ll"]);
    let mat_iface_syms =
        ir_defined_symbols(&std::fs::read_to_string(d.join("mat_iface.ll")).unwrap());
    assert!(
        mat_iface_syms
            .iter()
            .any(|(p, s)| p.starts_with("internal") && s == "_ZZL7stat_fnvENK3$_0clEv"),
        "static fn must stay $_0: {mat_iface_syms:?}"
    );
    assert!(
        mat_iface_syms.iter().any(|(p, s)| {
            p.starts_with("internal") && s == "_ZZN12_GLOBAL__N_15AnonS8noninl_fEvENK3$_0clEv"
        }),
        "unnamed-ns class non-inline member must stay $_0: {mat_iface_syms:?}"
    );
    for expected in [
        "_ZZNW6matrix1C16m_body_noninlineEvENKUlvE_clEv",
        "_ZZNW6matrix1C16m_body_noninlineEvENKUlvE0_clEv",
        "_ZZNW6matrix1C16m_body_noninlineEvENKUliE_clEi",
        "_ZNKW6matrix1C9sm_noninlMUlvE_clEv",
        "_ZNKW6matrix13ns_noninl_intMUlvE_clEv",
    ] {
        assert!(
            mat_iface_syms.iter().any(|(p, s)| p.contains("linkonce_odr") && s == expected),
            "missing {expected} in interface: {mat_iface_syms:?}"
        );
    }

    let mut mode_syms = Vec::new();
    for &(tag, flags) in WP4117_BMI_MODES {
        let pcm = format!("mat_{tag}.pcm");
        let ll = format!("use_{tag}.ll");
        let mut pre = vec!["-std=c++23"];
        pre.extend_from_slice(flags);
        pre.extend(["--precompile", "matrix.cppm", "-o", &pcm]);
        ok(&d, &pre);
        let mod_arg = format!("-fmodule-file=matrix={pcm}");
        ok(&d, &["-std=c++23", "-S", "-emit-llvm", &mod_arg, "use.cpp", "-o", &ll]);
        let syms = ir_defined_symbols(&std::fs::read_to_string(d.join(&ll)).unwrap());
        for &expected in WP4117_EXPECTED_IMPORTER_LINKONCE {
            assert!(
                syms.iter().any(|(p, s)| p.contains("linkonce_odr") && s == expected),
                "{tag}: missing linkonce_odr {expected} in importer:\n{syms:?}"
            );
        }
        assert!(
            syms.iter().any(|(p, s)| p.starts_with("internal") && s == "_ZZ7local_uvENK3$_0clEv"),
            "{tag}: importer's own non-inline fn must stay $_0: {syms:?}"
        );
        mode_syms.push((tag, syms));
    }
    assert_eq!(mode_syms[0].1, mode_syms[1].1, "kind1 vs kind2 capsule mismatch");
    assert_eq!(mode_syms[0].1, mode_syms[2].1, "kind1 vs kind2 image mismatch");
}

/// WP-4117: when a module interface with non-inline & inline class member
/// lambdas, NSDMIs, default arguments, static/namespace variables, nested
/// classes, multiple numbered lambdas, generic lambdas, and `decltype` as a
/// template argument is carried by a kind-2 declaration image (with the
/// source blanked), the importer reproduces the exact same IR and mangled
/// symbols as replay and runs cleanly.
#[test]
fn wp4117_declaration_image_noninline_class_lambdas() {
    let src = "\
export module img_lam;
export template<class T> int type_tag() { return sizeof(T); }

export struct C {
  int m_noninline() {
    auto a = [] { return 1; };
    auto b = [] { return 2; };
    auto c = [](int x) { return x + 3; };
    return a() + b() + c(4);
  }
  inline int m_inline() {
    auto a = [] { return 10; };
    auto b = [] { return 20; };
    return a() + b();
  }
  int n1 = [] { return 5; }() + [] { return 6; }();
  int n2 = [](auto x) { return x + 1; }(7);
  int d_noninline(int x = [] { return 2; }() + [] { return 3; }(),
                  int y = [] { return 4; }()) {
    return x + y;
  }
  static inline auto sm_inl = [] { return 11; };
  static int sm_noninl;
  int gen_noninline() {
    auto g = [](auto x, auto y) { return x + y; };
    return g(3, 4);
  }
  struct Inner {
    int im() { return [] { return 9; }(); }
    int in_nsdmi = [] { return 8; }();
    int in_d(int x = [] { return 7; }()) { return x; }
    static inline auto in_sv = [] { return 6; };
    struct Deep {
      int dm() { return [] { return 5; }(); }
    };
  };
};
int C::sm_noninl = [] { return 13; }();
export inline auto ns_inl_var = [] { return 14; };
export auto ns_noninl_var = [] { return 15; };
export int ns_noninl_int = [] { return 16; }();
";
    let run = "\
import img_lam;
extern \"C\" int printf(const char *, ...);
int main() {
  C c;
  int sum = c.m_noninline() + c.m_inline()
          + c.n1 + c.n2 + c.d_noninline()
          + C::sm_inl() + C::sm_noninl + c.gen_noninline()
          + C::Inner{}.im() + C::Inner{}.in_nsdmi + C::Inner{}.in_d()
          + C::Inner::in_sv() + C::Inner::Deep{}.dm()
          + ns_inl_var() + ns_noninl_var() + ns_noninl_int
          + type_tag<decltype(C::sm_inl)>()
          + type_tag<decltype(ns_noninl_var)>();
  printf(\"%d\\n\", sum);
  return 0;
}
";
    let err = "import img_lam;\nstatic_assert(sizeof(decltype(ns_noninl_var)) == 99);\n";
    // 10 + 30 + 11 + 8 + 9 + 11 + 13 + 7 + 9 + 8 + 7 + 6 + 5 + 14 + 15 + 16 + 1 + 1 = 181
    let (dir, errs) = image_round_trip("wp4117-img-lam", "img_lam", src, run, err, "181\n");
    assert!(errs.contains("static assertion failed"), "{errs}");
    let ir = std::fs::read_to_string(dir.join("u.ll")).unwrap();
    let syms = ir_defined_symbols(&ir);
    for expected in [
        "_ZNKW7img_lam1C2n1MUlvE_clEv",
        "_ZNKW7img_lam1C2n1MUlvE0_clEv",
        "_ZNKW7img_lam1C2n2MUlT_E_clIiEEDaS2_",
        "_ZZNW7img_lam1C11d_noninlineEiiEd0_NKUlvE_clEv",
        "_ZZNW7img_lam1C11d_noninlineEiiEd0_NKUlvE0_clEv",
        "_ZZNW7img_lam1C11d_noninlineEiiEd_NKUlvE_clEv",
        "_ZNKW7img_lam1C6sm_inlMUlvE_clEv",
        "_ZNKW7img_lam1C5Inner8in_nsdmiMUlvE_clEv",
        "_ZZNW7img_lam1C5Inner4in_dEiEd_NKUlvE_clEv",
        "_ZNKW7img_lam1C5Inner5in_svMUlvE_clEv",
        "_ZNKW7img_lam10ns_inl_varMUlvE_clEv",
        "_ZNKW7img_lam13ns_noninl_varMUlvE_clEv",
        "_ZW7img_lam8type_tagINS_1C6sm_inlMUlvE_EEiv",
        "_ZW7img_lam8type_tagINS_13ns_noninl_varMUlvE_EEiv",
    ] {
        assert!(
            syms.iter().any(|(p, s)| p.contains("linkonce_odr") && s == expected),
            "missing {expected} from declaration image:\n{syms:?}"
        );
    }
}

/// WP-4117: header units (`-fmodule-header`) preserve closure mangling
/// numbers and linkage across all three BMI modes (`kind=1`, `kind=2`
/// capsule, `kind=2` image).
#[test]
fn wp4117_header_unit_class_lambdas_all_bmi_modes() {
    let d = scratch("wp4117-header-unit");
    let hdr = "\
template<class T> int hu_tag() { return sizeof(T); }
struct HuS {
  auto m() {
    auto a = [] { return 1; };
    auto b = [] { return 42; };
    (void)a;
    return b;
  }
  auto gen() { return [](auto x, auto y) { return x + y; }; }
  int nsdmi = [] { return 10; }() + [] { return 2; }();
  int d(int x = [] { return 20; }()) { return x; }
  static inline auto sv = [] { return 30; };
  struct Inner {
    auto im() { return [] { return 5; }; }
  };
};
inline auto hu_v = [] { return 6; };
";
    let user = "\
import \"hu.hpp\";
int main() {
  HuS s;
  int r = s.m()() + s.gen()(2, 3) + s.nsdmi + s.d()
        + HuS::sv() + HuS::Inner{}.im()() + hu_v()
        + hu_tag<decltype(s.m())>() + hu_tag<decltype(hu_v)>();
  // 42 + 5 + 12 + 20 + 30 + 5 + 6 + 1 + 1 = 122
  return r == 122 ? 0 : 1;
}
";
    std::fs::write(d.join("hu.hpp"), hdr).unwrap();
    std::fs::write(d.join("u.cpp"), user).unwrap();

    let bmi_modes: &[(&str, &[&str])] = &[
        ("k1", &["-fkiln-bmi-kind=1"]),
        ("k2cap", &["-fkiln-bmi-kind=2", "-fno-kiln-bmi-image"]),
        ("k2img", &["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ];
    let expected_syms = [
        "_ZZN3HuS1mEvENKUlvE0_clEv",
        "_ZZN3HuS3genEvENKUlT_T0_E_clIiiEEDaS0_S1_",
        "_ZNK3HuS5nsdmiMUlvE_clEv",
        "_ZNK3HuS5nsdmiMUlvE0_clEv",
        "_ZZN3HuS1dEiEd_NKUlvE_clEv",
        "_ZNK3HuS2svMUlvE_clEv",
        "_ZZN3HuS5Inner2imEvENKUlvE_clEv",
        "_ZNK4hu_vMUlvE_clEv",
        "_Z6hu_tagIZN3HuS1mEvEUlvE0_Eiv",
        "_Z6hu_tagIN4hu_vMUlvE_EEiv",
    ];
    for &(tag, flags) in bmi_modes {
        let pcm = format!("hu_{tag}.pcm");
        let ll = format!("u_{tag}.ll");
        let exe = format!("a_{tag}.out");
        let mut pre = vec!["-std=c++23"];
        pre.extend_from_slice(flags);
        pre.extend(["-fmodule-header", "-xc++-header", "hu.hpp", "-o", &pcm]);
        ok(&d, &pre);
        let mf = format!("-fmodule-file={pcm}");
        ok(&d, &["-std=c++23", "-S", "-emit-llvm", &mf, "-I.", "u.cpp", "-o", &ll]);
        let syms = ir_defined_symbols(&std::fs::read_to_string(d.join(&ll)).unwrap());
        for expected in expected_syms {
            assert!(
                syms.iter().any(|(p, s)| p.contains("linkonce_odr") && s == expected),
                "{tag}: missing header-unit {expected}:\n{syms:?}"
            );
        }
        ok(&d, &["-std=c++23", &mf, "-I.", "u.cpp", "-o", &exe]);
        let st = Command::new(d.join(&exe)).status().unwrap();
        assert!(st.success(), "{tag}: header-unit binary failed: {st}");
    }
}

/// WP-4117: mixed object-file linking between kiln and clang++-22 in both
/// directions (kiln interface + clang-22 importer, and clang-22 interface +
/// kiln importer across all 3 BMI modes), verifying both runtime results and
/// cross-TU ABI identity of `type_id<decltype(lambda)>()` static anchors.
#[test]
fn wp4117_mixed_link_with_clang22() {
    let clang_ok = Command::new("clang++-22")
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !clang_ok {
        eprintln!("skipping: clang++-22 not found");
        return;
    }

    let d = scratch("wp4117-mixed-link");
    let iface = "\
export module mixed;
export template<class T> const void *type_id() {
  static int anchor;
  return &anchor;
}
export struct NC2 {
  auto m() {
    auto a = [] { return 1; };
    auto b = [] { return 42; };
    (void)a;
    return b;
  }
  auto gen() { return [](auto x, auto y) { return x + y; }; }
  int nsdmi = [] { return 10; }();
  int defarg(int x = [] { return 20; }()) { return x; }
  static inline auto sm = [] { return 30; };
  struct Inner {
    auto im() { return [] { return 5; }; }
  };
};
export inline auto iv = [] { return 6; };
export auto nv = [] { return 8; };
export const void *iface_m_id() { return type_id<decltype(NC2{}.m())>(); }
export const void *iface_nv_id() { return type_id<decltype(nv)>(); }
export const void *iface_sm_id() { return type_id<decltype(NC2::sm)>(); }
export const void *iface_im_id() { return type_id<decltype(NC2::Inner{}.im())>(); }
";
    let main_src = "\
import mixed;
int main() {
  NC2 c;
  int sum = c.m()() + c.gen()(2, 3) + c.nsdmi + c.defarg()
          + NC2::sm() + NC2::Inner{}.im()() + iv() + nv();
  bool same_m  = iface_m_id()  == type_id<decltype(c.m())>();
  bool same_nv = iface_nv_id() == type_id<decltype(nv)>();
  bool same_sm = iface_sm_id() == type_id<decltype(NC2::sm)>();
  bool same_im = iface_im_id() == type_id<decltype(NC2::Inner{}.im())>();
  return (sum == 126 && same_m && same_nv && same_sm && same_im) ? 0 : 1;
}
";
    std::fs::write(d.join("mixed.cppm"), iface).unwrap();
    std::fs::write(d.join("main.cpp"), main_src).unwrap();

    let run_clang = |args: &[&str]| {
        let o = Command::new("clang++-22")
            .args(args)
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "clang++-22 {args:?} failed:\n{}",
            String::from_utf8_lossy(&o.stderr)
        );
    };

    run_clang(&["-std=c++23", "--precompile", "mixed.cppm", "-o", "mc.pcm"]);
    run_clang(&["-std=c++23", "-c", "mc.pcm", "-o", "mc_iface.o"]);
    run_clang(&["-std=c++23", "-c", "-fmodule-file=mixed=mc.pcm", "main.cpp", "-o", "mc_imp.o"]);

    let bmi_modes: &[(&str, &[&str])] = &[
        ("k1", &["-fkiln-bmi-kind=1"]),
        ("k2cap", &["-fkiln-bmi-kind=2", "-fno-kiln-bmi-image"]),
        ("k2img", &["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ];
    for &(tag, flags) in bmi_modes {
        let pcm = format!("mk_{tag}.pcm");
        let k_iface_o = format!("mk_{tag}_iface.o");
        let k_imp_o = format!("mk_{tag}_imp.o");

        let mut pre = vec!["-std=c++23"];
        pre.extend_from_slice(flags);
        pre.extend(["--precompile", "mixed.cppm", "-o", &pcm]);
        ok(&d, &pre);

        let mut c_if = vec!["-std=c++23"];
        c_if.extend_from_slice(flags);
        c_if.extend(["-c", "mixed.cppm", "-o", &k_iface_o]);
        ok(&d, &c_if);

        let mf = format!("-fmodule-file=mixed={pcm}");
        ok(&d, &["-std=c++23", "-c", &mf, "main.cpp", "-o", &k_imp_o]);

        // Direction 1: kiln interface + clang-22 importer.
        let bin_kc = format!("bin_kc_{tag}");
        run_clang(&[&k_iface_o, "mc_imp.o", "-o", &bin_kc]);
        let st = Command::new(d.join(&bin_kc)).status().unwrap();
        assert!(st.success(), "{tag}: kiln-iface + clang22-imp failed: {st}");

        // Direction 2: clang-22 interface + kiln importer.
        let bin_ck = format!("bin_ck_{tag}");
        run_clang(&["mc_iface.o", &k_imp_o, "-o", &bin_ck]);
        let st = Command::new(d.join(&bin_ck)).status().unwrap();
        assert!(st.success(), "{tag}: clang22-iface + kiln-imp failed: {st}");
    }
}

const WP4144_IFACE_SRC: &str = "\
export module m;
export int side();

namespace {
struct A { int x; };
}

static int sf1() {
  auto a = [] { return side() + 30; };
  auto b = [] { return side() + 31; };
  return a() + b();
}
static int s1 = [] { return side() + 10; }();
static auto v1 = [] { return side() + 20; };
static auto v2 = [] { return side() + 25; };
template<class T> void tf_plain(T) {}

export int run();

module :private;

template<class T> void tf_anon(T, A) {}
void ga(A) { (void)[] { return side() + 50; }(); }
static int ps1 = [] { return side() + 60; }();
static auto pv1 = [] { return side() + 70; };

int run() {
  ga(A{1});
  tf_plain(A{1});
  tf_anon(1, A{1});
  return sf1() + v1() + v2() + pv1() + s1 + ps1;
}
";

const WP4144_IMPL_IFACE_SRC: &str = "\
export module m_imp;
export int side();
export int run_imp();
";

const WP4144_IMPL_SRC: &str = "\
module m_imp;
static int s1 = [] { return side() + 10; }();
static auto v1 = [] { return side() + 20; };
int run_imp() { return s1 + v1(); }
";

fn wp4144_lambda_tags(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        if line.starts_with("define ") {
            cur = line
                .split('@')
                .nth(1)
                .and_then(|r| r.split('(').next())
                .map(|s| s.trim_matches('"').to_owned());
        } else if let Some(ref sym) = cur
            && sym.contains("$_")
            && let Some(rhs) = line.split("add nsw i32 ").nth(1)
            && let Some(k) = rhs.split(", ").nth(1)
        {
            out.push((sym.clone(), k.trim().to_owned()));
        }
    }
    out.sort();
    out
}

/// WP-4144: (1) a private-module-fragment function (or template pattern) with
/// an anonymous-namespace parameter type has unique-external/internal linkage
/// and must not carry a `W<module>` prefix, whereas a module-linkage template
/// instantiated with an anonymous-namespace argument keeps `W<module>`;
/// (2) dynamic global variable initializers in named module units (interface
/// and implementation units) are deferred after top-level declarations so
/// internal `$_N` lambda ordinals match clang 22.
#[test]
fn wp4144_module_anon_param_and_internal_lambda_ordinals() {
    let d = scratch("wp4144-mod-mangle");
    std::fs::write(d.join("m.cppm"), WP4144_IFACE_SRC).unwrap();
    std::fs::write(d.join("m_imp.cppm"), WP4144_IMPL_IFACE_SRC).unwrap();
    std::fs::write(d.join("m_imp.cpp"), WP4144_IMPL_SRC).unwrap();

    ok(&d, &["-std=c++23", "-S", "-emit-llvm", "m.cppm", "-o", "m.ll"]);
    let ir = std::fs::read_to_string(d.join("m.ll")).unwrap();
    let syms = ir_defined_symbols(&ir);

    // PMF function with anon-ns parameter type and its lambda carry no `W1m`.
    assert!(
        syms.iter().any(|(p, s)| p.starts_with("internal") && s == "_Z2gaN12_GLOBAL__N_11AE"),
        "ga(A) must omit W1m module tag: {syms:?}"
    );
    assert!(
        !syms.iter().any(|(_, s)| s.contains("_ZW1m2ga")),
        "ga(A) must not carry W1m: {syms:?}"
    );
    assert!(
        syms.iter()
            .any(|(p, s)| p.starts_with("internal") && s == "_ZZ2gaN12_GLOBAL__N_11AEENK3$_0clEv"),
        "ga(A)'s lambda must omit W1m: {syms:?}"
    );
    assert!(
        syms.iter().any(|(p, s)| {
            p.starts_with("internal") && s == "_Z7tf_anonIiEvT_N12_GLOBAL__N_11AE"
        }),
        "tf_anon(T, A) must omit W1m: {syms:?}"
    );
    assert!(
        syms.iter().any(|(p, s)| {
            p.starts_with("internal") && s == "_ZW1m8tf_plainIN12_GLOBAL__N_11AEEvT_"
        }),
        "tf_plain<A> must keep W1m: {syms:?}"
    );

    let kiln_tags = wp4144_lambda_tags(&ir);
    assert_eq!(
        kiln_tags,
        vec![
            ("_ZNK3$_0clEv".to_owned(), "20".to_owned()),
            ("_ZNK3$_1clEv".to_owned(), "25".to_owned()),
            ("_ZNK3$_2clEv".to_owned(), "70".to_owned()),
            ("_ZNK3$_3clEv".to_owned(), "10".to_owned()),
            ("_ZNK3$_4clEv".to_owned(), "60".to_owned()),
            ("_ZZ2gaN12_GLOBAL__N_11AEENK3$_0clEv".to_owned(), "50".to_owned()),
            ("_ZZL3sf1vENK3$_0clEv".to_owned(), "30".to_owned()),
            ("_ZZL3sf1vENK3$_1clEv".to_owned(), "31".to_owned()),
        ],
        "kiln $_N ordinals in module interface unit"
    );

    // Module implementation unit defers dynamic init similarly.
    ok(&d, &["-std=c++23", "--precompile", "m_imp.cppm", "-o", "m_imp.pcm"]);
    ok(
        &d,
        &[
            "-std=c++23",
            "-fmodule-file=m_imp=m_imp.pcm",
            "-S",
            "-emit-llvm",
            "m_imp.cpp",
            "-o",
            "m_imp.ll",
        ],
    );
    let imp_ir = std::fs::read_to_string(d.join("m_imp.ll")).unwrap();
    assert_eq!(
        wp4144_lambda_tags(&imp_ir),
        vec![
            ("_ZNK3$_0clEv".to_owned(), "20".to_owned()),
            ("_ZNK3$_1clEv".to_owned(), "10".to_owned()),
        ],
        "kiln $_N ordinals in module implementation unit"
    );

    // Cross-check directly against clang++-22 when available.
    let clang_ok = Command::new("clang++-22")
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !clang_ok {
        eprintln!("skipping clang++-22 cross-check in wp4144: clang++-22 not found");
        return;
    }
    let out = Command::new("clang++-22")
        .args(["-std=c++23", "-S", "-emit-llvm", "-o", "-", "m.cppm"])
        .current_dir(&d)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "clang++-22 failed:\n{}", String::from_utf8_lossy(&out.stderr));
    let clang_ir = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        kiln_tags,
        wp4144_lambda_tags(&clang_ir),
        "kiln vs clang++-22 $_N ordinals in m.cppm"
    );
    let mut k_syms: Vec<String> = syms.into_iter().map(|(_, s)| s).collect();
    let mut c_syms: Vec<String> =
        ir_defined_symbols(&clang_ir).into_iter().map(|(_, s)| s).collect();
    k_syms.sort();
    c_syms.sort();
    assert_eq!(k_syms, c_syms, "kiln vs clang++-22 defined symbols in m.cppm");
}

/// WP-4144 (compat=19): under `-fclang-compat=19`, dynamic global variable
/// initializers in named module units are NOT deferred past top-level
/// declarations, so internal `$_N` lambda ordinals stay in declaration order
/// (`$_0 -> 10`, `$_1 -> 20`, `$_2 -> 25`), matching clang 19.
#[test]
fn wp4144_compat19_preserves_declaration_order_lambda_ordinals() {
    let d = scratch("wp4144-compat19");
    let src = "\
export module m;
export int side();
static int s1 = [] { return side() + 10; }();
static auto v1 = [] { return side() + 20; };
static auto v2 = [] { return side() + 25; };
export int run() { return s1 + v1() + v2(); }
";
    std::fs::write(d.join("m.cppm"), src).unwrap();
    ok(&d, &["-std=c++23", "-fclang-compat=19", "-S", "-emit-llvm", "m.cppm", "-o", "m.ll"]);
    let ir = std::fs::read_to_string(d.join("m.ll")).unwrap();
    let kiln_tags = wp4144_lambda_tags(&ir);
    assert_eq!(
        kiln_tags,
        vec![
            ("_ZNK3$_0clEv".to_owned(), "10".to_owned()),
            ("_ZNK3$_1clEv".to_owned(), "20".to_owned()),
            ("_ZNK3$_2clEv".to_owned(), "25".to_owned()),
        ],
        "kiln -fclang-compat=19 $_N ordinals in module interface unit"
    );

    let clang19_ok = Command::new("clang++-19")
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !clang19_ok {
        eprintln!("skipping clang++-19 cross-check in wp4144_compat19: clang++-19 not found");
        return;
    }
    let out = Command::new("clang++-19")
        .args(["-std=c++23", "-S", "-emit-llvm", "-o", "-", "m.cppm"])
        .current_dir(&d)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "clang++-19 failed:\n{}", String::from_utf8_lossy(&out.stderr));
    let clang_ir = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        kiln_tags,
        wp4144_lambda_tags(&clang_ir),
        "kiln -fclang-compat=19 vs clang++-19 $_N ordinals in m.cppm"
    );
}

fn has_tool(bin: &str) -> bool {
    Command::new(bin)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

const WP4239_UNNAMED_SRC: &str = r"export module m;
export void go();
module :private;
struct { int a; } s1;
static struct { int a; } s2;
union { int u; } u1;
enum { E1 } e1;
typedef struct { int a; } TS;
typedef enum { TE1 } TE;
struct __attribute__((internal_linkage)) ILStruct {};
template<class T> struct Box { void mf() {} };
template<class T> struct __attribute__((internal_linkage)) ILBox { void mf() {} };
namespace N {
  struct { int a; } ns_s;
  static struct { int a; } ns_s2;
  enum { NE1 } ns_e;
  typedef struct { int a; } NTS;
}
namespace {
  struct NamedInAnon { int a; };
  struct { int a; } anon_s;
  typedef struct { int a; } AnonTS;
  enum { AE1 } anon_e;
  template<class T> struct AnonBox { void mf() {} };
}
void t_s1(decltype(s1)) {}
void t_s2(decltype(s2)) {}
void t_u1(decltype(u1)) {}
void t_e1(decltype(e1)) {}
void t_ts(TS) {}
void t_te(TE) {}
void t_ils(ILStruct) {}
void t_ns_s(decltype(N::ns_s)) {}
void t_ns_s2(decltype(N::ns_s2)) {}
void t_ns_e(decltype(N::ns_e)) {}
void t_nts(N::NTS) {}
void t_anon(NamedInAnon) {}
void t_anon_s(decltype(anon_s)) {}
void t_anon_ts(AnonTS) {}
void t_anon_e(decltype(anon_e)) {}
void t_box_s1(Box<decltype(s1)>) {}
void t_box_anon(Box<NamedInAnon>) {}
void t_anonbox(AnonBox<int>) {}
template<class T> void tmpl(T) {}
template<template<class> class TT> void ttmpl() {}
void go() {
  t_s1(s1); t_s2(s2); t_u1(u1); t_e1(e1);
  t_ts({}); t_te(TE1); t_ils({});
  t_ns_s(N::ns_s); t_ns_s2(N::ns_s2); t_ns_e(N::ns_e); t_nts({});
  t_anon({}); t_anon_s(anon_s); t_anon_ts({}); t_anon_e(anon_e);
  t_box_s1({}); t_box_anon({}); t_anonbox({});
  Box<decltype(s1)>{}.mf();
  Box<NamedInAnon>{}.mf();
  ILBox<int>{}.mf();
  AnonBox<int>{}.mf();
  tmpl(s1); tmpl(e1); tmpl(TS{}); tmpl(N::ns_s); tmpl(NamedInAnon{}); tmpl(ILStruct{});
  ttmpl<Box>(); ttmpl<AnonBox>(); ttmpl<ILBox>();
}
";

const WP4239_UNNAMED_METHODS_SRC: &str = r"export module mm;
export int go();
module :private;
namespace N {
  struct { int f() { return 2; } } ns_m;
}
struct { int f() { return 1; } } s_m;
int go() { return s_m.f() + N::ns_m.f(); }
";

/// WP-4239 (item 1): unnamed internal types (structs, unions, enums without a
/// typedef name for linkage), anonymous-namespace tags, and `internal_linkage`
/// classes / class-template specializations inside a named module must NOT
/// carry a `W<module>` prefix, while typedef-named unnamed tags, module-linkage
/// class templates instantiated with unnamed/internal arguments, and
/// template-template arguments keep `W<module>` (exact symbol parity, including
/// `$_N` ordinals, against both clang 22 and clang 19).
#[test]
fn wp4239_unnamed_internal_module_types() {
    let d = scratch("wp4239-unnamed-mod");
    std::fs::write(d.join("m.cppm"), WP4239_UNNAMED_SRC).unwrap();

    ok(&d, &["-std=c++23", "-S", "-emit-llvm", "m.cppm", "-o", "m22.ll"]);
    let ir22 = std::fs::read_to_string(d.join("m22.ll")).unwrap();
    let mut k22: Vec<String> = ir_defined_symbols(&ir22).into_iter().map(|(_, s)| s).collect();
    k22.sort();

    for s in &k22 {
        assert!(!s.contains("W1m3$_") && !s.contains("W1m4$_"), "unexpected W1m before $_: {s}");
        assert!(!s.contains("S_3$_") && !s.contains("S_4$_"), "unexpected S_ before $_: {s}");
    }
    assert!(k22.iter().any(|s| s == "_ZW1m4t_tsS_2TS"), "typedef-named TS keeps W1m: {k22:?}");
    assert!(k22.iter().any(|s| s == "_ZW1m5t_ntsN1NS_3NTSE"), "N::NTS keeps W1m: {k22:?}");
    assert!(k22.iter().any(|s| s == "_ZNL5ILBoxIiE2mfEv"), "ILBox<int>::mf omits W1m: {k22:?}");
    assert!(k22.iter().any(|s| s == "_ZW1m5ttmplIS_5ILBoxEvv"), "ttmpl<ILBox> keeps S_: {k22:?}");

    if has_tool("clang++-22") {
        let out = Command::new("clang++-22")
            .args(["-std=c++23", "-S", "-emit-llvm", "-o", "-", "m.cppm"])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "clang++-22 failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let mut c22: Vec<String> = ir_defined_symbols(&String::from_utf8_lossy(&out.stdout))
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        c22.sort();
        assert_eq!(k22, c22, "kiln vs clang++-22 defined symbols for unnamed module types");
    } else {
        eprintln!("skipping clang++-22 cross-check in wp4239_unnamed: clang++-22 not found");
    }

    ok(&d, &["-std=c++23", "-fclang-compat=19", "-S", "-emit-llvm", "m.cppm", "-o", "m19.ll"]);
    let ir19 = std::fs::read_to_string(d.join("m19.ll")).unwrap();
    let mut k19: Vec<String> = ir_defined_symbols(&ir19).into_iter().map(|(_, s)| s).collect();
    k19.sort();
    for s in &k19 {
        assert!(!s.contains("W1m3$_") && !s.contains("W1m4$_"), "compat=19 W1m before $_: {s}");
        assert!(!s.contains("S_3$_") && !s.contains("S_4$_"), "compat=19 S_ before $_: {s}");
    }
    if has_tool("clang++-19") {
        let out = Command::new("clang++-19")
            .args(["-std=c++23", "-S", "-emit-llvm", "-o", "-", "m.cppm"])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "clang++-19 failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let mut c19: Vec<String> = ir_defined_symbols(&String::from_utf8_lossy(&out.stdout))
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        c19.sort();
        assert_eq!(
            k19, c19,
            "kiln -fclang-compat=19 vs clang++-19 exact defined symbols (including $_N)"
        );
    } else {
        eprintln!("skipping clang++-19 cross-check in wp4239_unnamed: clang++-19 not found");
    }
}

/// WP-4239 (item 1, inline methods): inline member functions of unnamed structs
/// at file and namespace scope omit `W<module>`. Under compat=22 kiln matches
/// `clang++-22`'s exact declaration-order `$_N` (`N::ns_m` -> `$_0`, `s_m` ->
/// `$_1`). Under `clang++-19`, module interface units assign `$_N` to inline
/// methods of unnamed structs in call order (`s_m` -> `$_0`, `N::ns_m` ->
/// `$_1`), while kiln preserves declaration order; both omit `W2mm`.
#[test]
fn wp4239_unnamed_struct_inline_methods() {
    let d = scratch("wp4239-unnamed-methods");
    std::fs::write(d.join("mm.cppm"), WP4239_UNNAMED_METHODS_SRC).unwrap();

    ok(&d, &["-std=c++23", "-S", "-emit-llvm", "mm.cppm", "-o", "mm22.ll"]);
    let mut kiln_22: Vec<String> =
        ir_defined_symbols(&std::fs::read_to_string(d.join("mm22.ll")).unwrap())
            .into_iter()
            .map(|(_, s)| s)
            .collect();
    kiln_22.sort();
    assert_eq!(
        kiln_22,
        vec![
            "_ZGIW2mm".to_owned(),
            "_ZN1N3$_01fEv".to_owned(),
            "_ZN3$_11fEv".to_owned(),
            "_ZW2mm2gov".to_owned(),
        ],
        "kiln compat=22 unnamed-struct inline methods"
    );
    if has_tool("clang++-22") {
        let out = Command::new("clang++-22")
            .args(["-std=c++23", "-S", "-emit-llvm", "-o", "-", "mm.cppm"])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success());
        let mut clang_22: Vec<String> = ir_defined_symbols(&String::from_utf8_lossy(&out.stdout))
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        clang_22.sort();
        assert_eq!(kiln_22, clang_22, "kiln vs clang++-22 unnamed-struct inline methods");
    }

    ok(&d, &["-std=c++23", "-fclang-compat=19", "-S", "-emit-llvm", "mm.cppm", "-o", "mm19.ll"]);
    let mut kiln_19: Vec<String> =
        ir_defined_symbols(&std::fs::read_to_string(d.join("mm19.ll")).unwrap())
            .into_iter()
            .map(|(_, s)| s)
            .collect();
    kiln_19.sort();
    assert_eq!(
        kiln_19,
        vec![
            "_ZGIW2mm".to_owned(),
            "_ZN1N3$_01fEv".to_owned(),
            "_ZN3$_11fEv".to_owned(),
            "_ZW2mm2gov".to_owned(),
        ],
        "kiln compat=19 unnamed-struct inline methods omit W2mm"
    );
    if has_tool("clang++-19") {
        let out = Command::new("clang++-19")
            .args(["-std=c++23", "-S", "-emit-llvm", "-o", "-", "mm.cppm"])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success());
        let mut clang_19: Vec<String> = ir_defined_symbols(&String::from_utf8_lossy(&out.stdout))
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        clang_19.sort();
        assert_eq!(
            clang_19,
            vec![
                "_ZGIW2mm".to_owned(),
                "_ZN1N3$_11fEv".to_owned(),
                "_ZN3$_01fEv".to_owned(),
                "_ZW2mm2gov".to_owned(),
            ],
            "clang++-19 unnamed-struct inline methods omit W2mm (call-order $_N)"
        );
    }
}

const WP4239_STATIC_FN_IFACE_SRC: &str = r"export module m;
export int side();
static int sf1() {
  auto a = [] { return side() + 30; };
  auto b = [] { return side() + 31; };
  return a() + b();
}
static int sf_from_g() {
  return [] { return side() + 32; }();
}
static int s1 = [] { return side() + 10; }();
export int f1() { return sf1(); }
int g_calls_sf = sf_from_g() + [] { return side() + 11; }();
static int s2 = [] { return side() + 12; }();
inline int inl_var = [] { return side() + 13; }();
template<class T> int vt = [] { return side() + 14; }();
static auto v1 = [] { return side() + 20; };
export int run() { return f1() + s1 + g_calls_sf + s2 + inl_var + vt<int> + v1(); }
";

const WP4239_STATIC_FN_IMP_SRC: &str = r"module mi;
static int sf() { return [] { return side() + 30; }(); }
int helper() { return sf(); }
static int s1 = [] { return side() + 10; }();
static auto v1 = [] { return side() + 20; };
int run() { return helper() + s1 + v1(); }
";

/// WP-4239 (item 2, interface unit): under default `-fclang-compat=22`, dynamic
/// global variable initializers in a named module interface unit share clang's
/// `DeferredDeclsToEmit` (`to_emit`) worklist with deferred `static` / inline /
/// template functions, so interleaving static functions containing lambdas with
/// global/static variable initializers produces exact `$_N` ordinals and
/// defined symbols matching `clang++-22`. Under `-fclang-compat=19`, the
/// interface unit keeps eager declaration-order emission, producing exact `$_N`
/// ordinals and defined symbols matching `clang++-19` (module implementation
/// units are covered separately by `wp4239_static_fn_lambdas_impl_unit_ordinals`).
#[test]
fn wp4239_static_fn_lambdas_module_ordinals() {
    let d = scratch("wp4239-static-fn-lambdas");
    std::fs::write(d.join("m.cppm"), WP4239_STATIC_FN_IFACE_SRC).unwrap();

    ok(&d, &["-std=c++23", "-S", "-emit-llvm", "m.cppm", "-o", "m.ll"]);
    let ir = std::fs::read_to_string(d.join("m.ll")).unwrap();
    let k_tags = wp4144_lambda_tags(&ir);
    assert_eq!(
        k_tags,
        vec![
            ("_ZNK3$_0clEv".to_owned(), "20".to_owned()),
            ("_ZNK3$_1clEv".to_owned(), "10".to_owned()),
            ("_ZNK3$_5clEv".to_owned(), "12".to_owned()),
            ("_ZZL3sf1vENK3$_0clEv".to_owned(), "30".to_owned()),
            ("_ZZL3sf1vENK3$_1clEv".to_owned(), "31".to_owned()),
            ("_ZZL9sf_from_gvENK3$_0clEv".to_owned(), "32".to_owned()),
        ],
        "kiln compat=22 $_N ordinals with interleaved static fn lambdas"
    );

    if has_tool("clang++-22") {
        let out = Command::new("clang++-22")
            .args(["-std=c++23", "-S", "-emit-llvm", "-o", "-", "m.cppm"])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "clang++-22 failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let clang_ir = String::from_utf8_lossy(&out.stdout);
        assert_eq!(k_tags, wp4144_lambda_tags(&clang_ir), "kiln vs clang++-22 $_N ordinals");
        let mut ks: Vec<String> = ir_defined_symbols(&ir).into_iter().map(|(_, s)| s).collect();
        let mut cs: Vec<String> =
            ir_defined_symbols(&clang_ir).into_iter().map(|(_, s)| s).collect();
        ks.sort();
        cs.sort();
        assert_eq!(ks, cs, "kiln vs clang++-22 full defined symbol list");
    } else {
        eprintln!("skipping clang++-22 cross-check in wp4239_static_fn: clang++-22 not found");
    }

    ok(&d, &["-std=c++23", "-fclang-compat=19", "-S", "-emit-llvm", "m.cppm", "-o", "m19.ll"]);
    let ir19 = std::fs::read_to_string(d.join("m19.ll")).unwrap();
    let k19_tags = wp4144_lambda_tags(&ir19);
    assert_eq!(
        k19_tags,
        vec![
            ("_ZNK3$_0clEv".to_owned(), "10".to_owned()),
            ("_ZNK3$_1clEv".to_owned(), "11".to_owned()),
            ("_ZNK3$_2clEv".to_owned(), "12".to_owned()),
            ("_ZNK3$_3clEv".to_owned(), "20".to_owned()),
            ("_ZZL3sf1vENK3$_0clEv".to_owned(), "30".to_owned()),
            ("_ZZL3sf1vENK3$_1clEv".to_owned(), "31".to_owned()),
            ("_ZZL9sf_from_gvENK3$_0clEv".to_owned(), "32".to_owned()),
        ],
        "kiln compat=19 $_N ordinals with interleaved static fn lambdas"
    );

    if has_tool("clang++-19") {
        let out = Command::new("clang++-19")
            .args(["-std=c++23", "-S", "-emit-llvm", "-o", "-", "m.cppm"])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "clang++-19 failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let clang19_ir = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            k19_tags,
            wp4144_lambda_tags(&clang19_ir),
            "kiln compat=19 vs clang++-19 $_N ordinals"
        );
        let mut ks: Vec<String> = ir_defined_symbols(&ir19).into_iter().map(|(_, s)| s).collect();
        let mut cs: Vec<String> =
            ir_defined_symbols(&clang19_ir).into_iter().map(|(_, s)| s).collect();
        ks.sort();
        cs.sort();
        assert_eq!(ks, cs, "kiln compat=19 vs clang++-19 full defined symbol list");
    } else {
        eprintln!("skipping clang++-19 cross-check in wp4239_static_fn: clang++-19 not found");
    }
}

/// WP-4239 (item 2, impl unit): module implementation units (`module mi;`)
/// defer dynamic variable initializers into `to_emit` under both
/// `-fclang-compat=22` and `-fclang-compat=19`, matching clang 22 and clang 19.
#[test]
fn wp4239_static_fn_lambdas_impl_unit_ordinals() {
    let d = scratch("wp4239-static-fn-impl");
    std::fs::write(d.join("mi.cppm"), "export module mi;\nexport int side();\nexport int run();\n")
        .unwrap();
    std::fs::write(d.join("mi.cpp"), WP4239_STATIC_FN_IMP_SRC).unwrap();

    for (compat, clang_bin) in [(22u32, "clang++-22"), (19u32, "clang++-19")] {
        let cflag = format!("-fclang-compat={compat}");
        let pcm = format!("mi_{compat}.pcm");
        let ll = format!("mi_{compat}.ll");
        ok(&d, &["-std=c++23", &cflag, "--precompile", "mi.cppm", "-o", &pcm]);
        ok(
            &d,
            &[
                "-std=c++23",
                &cflag,
                &format!("-fmodule-file=mi={pcm}"),
                "-S",
                "-emit-llvm",
                "mi.cpp",
                "-o",
                &ll,
            ],
        );
        let k_imp = wp4144_lambda_tags(&std::fs::read_to_string(d.join(&ll)).unwrap());
        assert_eq!(
            k_imp,
            vec![
                ("_ZNK3$_0clEv".to_owned(), "20".to_owned()),
                ("_ZNK3$_2clEv".to_owned(), "10".to_owned()),
                ("_ZZL2sfvENK3$_0clEv".to_owned(), "30".to_owned()),
            ],
            "kiln compat={compat} impl unit $_N ordinals"
        );
        if has_tool(clang_bin) {
            let cpcm = format!("mi_c{compat}.pcm");
            assert!(
                Command::new(clang_bin)
                    .args(["-std=c++23", "--precompile", "mi.cppm", "-o", &cpcm])
                    .current_dir(&d)
                    .status()
                    .unwrap()
                    .success()
            );
            let r1 = Command::new(clang_bin)
                .args([
                    "-std=c++23",
                    &format!("-fmodule-file=mi={cpcm}"),
                    "-S",
                    "-emit-llvm",
                    "mi.cpp",
                    "-o",
                    "-",
                ])
                .current_dir(&d)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert!(r1.status.success());
            assert_eq!(
                k_imp,
                wp4144_lambda_tags(&String::from_utf8_lossy(&r1.stdout)),
                "kiln compat={compat} vs {clang_bin} impl unit $_N ordinals"
            );
        } else {
            eprintln!("skipping {clang_bin} impl cross-check in wp4239_static_fn");
        }
    }
}

const WP4239_PRIO_MOD_SRC: &str = r#"export module m;
extern "C" int printf(const char*, ...);
export struct Log {
  int id;
  Log(int i) : id(i) { printf("+%d ", id); }
  ~Log() { printf(id == 4 ? "-%d\n" : "-%d ", id); }
};
Log ord1(1);
export inline Log einl(2);
export template<class T> Log vt(3);
inline Log prio_inl __attribute__((init_priority(200))) (4);
template<class T> Log prio_vt __attribute__((init_priority(300))) (5);
Log ord2(6);
export int use_m() {
  return ord1.id + einl.id + vt<int>.id + prio_inl.id + prio_vt<int>.id + ord2.id;
}
"#;

const WP4239_PRIO_MAIN_SRC: &str = r#"import m;
extern "C" int printf(const char*, ...);
Log main_ord(10);
int main() {
  printf("main(%d) ", use_m() + main_ord.id);
  return 0;
}
"#;

const WP4239_PLAIN_MOD_SRC: &str = r#"export module mp;
extern "C" int printf(const char*, ...);
export struct Log {
  int id;
  Log(int i) : id(i) { printf("+%d ", id); }
  ~Log() { printf(id == 2 ? "-%d\n" : "-%d ", id); }
};
Log ord1(1);
export inline Log einl(2);
export template<class T> Log vt(3);
Log ord2(4);
export int use_mp() { return ord1.id + einl.id + vt<int>.id + ord2.id; }
"#;

const WP4239_PLAIN_MAIN_SRC: &str = r#"import mp;
extern "C" int printf(const char*, ...);
Log main_ord(10);
int main() {
  printf("main(%d) ", use_mp() + main_ord.id);
  return 0;
}
"#;

fn wp4239_run_init_order_pair(
    d: &Path,
    mod_name: &str,
    mod_file: &str,
    main_file: &str,
    expected_stdout: &str,
) {
    for (compat, clang_bin) in [(22u32, "clang++-22"), (19u32, "clang++-19")] {
        let cflag = format!("-fclang-compat={compat}");
        let pcm = format!("{mod_name}_{compat}.pcm");
        let mo = format!("{mod_name}_{compat}.o");
        let maino = format!("main_{mod_name}_{compat}.o");
        let exe = format!("prog_{mod_name}_{compat}");
        ok(d, &["-std=c++23", &cflag, "--precompile", mod_file, "-o", &pcm]);
        ok(d, &["-std=c++23", &cflag, "-c", &pcm, "-o", &mo]);
        ok(
            d,
            &[
                "-std=c++23",
                &cflag,
                "-c",
                &format!("-fmodule-file={mod_name}={pcm}"),
                main_file,
                "-o",
                &maino,
            ],
        );
        ok(d, &[&mo, &maino, "-o", &exe]);
        let run = Command::new(d.join(&exe)).output().unwrap();
        assert!(run.status.success());
        let k_out = String::from_utf8_lossy(&run.stdout).into_owned();
        assert_eq!(k_out, expected_stdout, "kiln compat={compat} {mod_name} init/dtor order");

        if has_tool(clang_bin) {
            let cpcm = format!("{mod_name}_c{compat}.pcm");
            let cmo = format!("{mod_name}_c{compat}.o");
            let cmaino = format!("main_{mod_name}_c{compat}.o");
            let cexe = format!("prog_{mod_name}_c{compat}");
            for args in [
                vec!["-std=c++23", "--precompile", mod_file, "-o", &cpcm],
                vec!["-std=c++23", "-c", &cpcm, "-o", &cmo],
            ] {
                assert!(
                    Command::new(clang_bin).args(&args).current_dir(d).status().unwrap().success()
                );
            }
            let mf = format!("-fmodule-file={mod_name}={cpcm}");
            assert!(
                Command::new(clang_bin)
                    .args(["-std=c++23", "-c", &mf, main_file, "-o", &cmaino])
                    .current_dir(d)
                    .status()
                    .unwrap()
                    .success()
            );
            assert!(
                Command::new(clang_bin)
                    .args([&cmo, &cmaino, "-o", &cexe])
                    .current_dir(d)
                    .status()
                    .unwrap()
                    .success()
            );
            let c_run = Command::new(d.join(&cexe)).output().unwrap();
            assert!(c_run.status.success());
            assert_eq!(
                k_out,
                String::from_utf8_lossy(&c_run.stdout),
                "kiln compat={compat} vs {clang_bin} {mod_name} init/dtor order"
            );
        } else {
            eprintln!("skipping {clang_bin} cross-check in wp4239_init_order ({mod_name})");
        }
    }
}

/// WP-4239 (item 3): verify exact IR (`@llvm.global_ctors` and `_ZGIW`) and
/// runtime init + `__cxa_atexit` destruction order for ordered, inline,
/// variable-template, and `init_priority` (including inherited `init_priority`
/// on variable templates) variables in a named module unit against both
/// `clang++-22` and `clang++-19`.
#[test]
fn wp4239_module_inline_and_var_template_init_order() {
    let d = scratch("wp4239-mod-init-order");
    std::fs::write(d.join("m.cppm"), WP4239_PRIO_MOD_SRC).unwrap();
    std::fs::write(d.join("main.cpp"), WP4239_PRIO_MAIN_SRC).unwrap();
    std::fs::write(d.join("mp.cppm"), WP4239_PLAIN_MOD_SRC).unwrap();
    std::fs::write(d.join("mainp.cpp"), WP4239_PLAIN_MAIN_SRC).unwrap();

    for (compat, clang_bin) in [(22u32, "clang++-22"), (19u32, "clang++-19")] {
        let ll = format!("m_{compat}.ll");
        ok(
            &d,
            &[
                "-std=c++23",
                &format!("-fclang-compat={compat}"),
                "-S",
                "-emit-llvm",
                "m.cppm",
                "-o",
                &ll,
            ],
        );
        let ir = std::fs::read_to_string(d.join(&ll)).unwrap();
        let ctors = ir
            .lines()
            .find(|l| l.starts_with("@llvm.global_ctors"))
            .expect("kiln @llvm.global_ctors");
        assert!(ctors.contains("@_ZW1m4einl"), "expected einl comdat ctor: {ctors}");
        assert!(ctors.contains("@_ZW1m2vtIiE"), "expected vt<int> comdat ctor: {ctors}");
        assert!(!ctors.contains("@_ZW1m7prio_vt"), "prio_vt must run inside _ZGIW1m: {ctors}");
        assert!(!ctors.contains("@_ZW1m8prio_inl"), "prio_inl must run inside _ZGIW1m: {ctors}");
        assert!(
            ctors.find("@_ZW1m4einl") < ctors.find("@_ZGIW1m")
                && ctors.find("@_ZW1m2vtIiE") < ctors.find("@_ZGIW1m"),
            "comdat inline/vt ctors must precede _ZGIW1m: {ctors}"
        );
        if has_tool(clang_bin) {
            let r_ir = Command::new(clang_bin)
                .args(["-std=c++23", "-S", "-emit-llvm", "m.cppm", "-o", "-"])
                .current_dir(&d)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert!(r_ir.status.success());
            let c_ir = String::from_utf8_lossy(&r_ir.stdout);
            let c_ctors = c_ir
                .lines()
                .find(|l| l.starts_with("@llvm.global_ctors"))
                .expect("clang @llvm.global_ctors");
            assert!(
                c_ctors.find("@_ZW1m4einl") < c_ctors.find("@_ZGIW1m")
                    && c_ctors.find("@_ZW1m2vtIiE") < c_ctors.find("@_ZGIW1m")
                    && !c_ctors.contains("@_ZW1m7prio_vt"),
                "{clang_bin} @llvm.global_ctors shape: {c_ctors}"
            );
        }
    }

    wp4239_run_init_order_pair(
        &d,
        "m",
        "m.cppm",
        "main.cpp",
        "+4 +5 +1 +6 +2 +3 +10 main(31) -10 -3 -2 -6 -1 -5 -4\n",
    );
    wp4239_run_init_order_pair(
        &d,
        "mp",
        "mp.cppm",
        "mainp.cpp",
        "+2 +3 +1 +4 +10 main(20) -10 -4 -1 -3 -2\n",
    );
}

const WP4239_INIT_PRIORITY_CASES: &[(&str, &str, Option<u32>)] = &[
    (
        "two_redecls_then_def",
        "struct S { S(); };\n\
         extern S x __attribute__((init_priority(200)));\n\
         extern S x __attribute__((init_priority(300)));\n\
         S x;\n",
        Some(300),
    ),
    (
        "redecl_then_def_attr",
        "struct S { S(); };\n\
         extern S x __attribute__((init_priority(200)));\n\
         S x __attribute__((init_priority(300)));\n",
        Some(300),
    ),
    (
        "redecl_then_def_then_redecl",
        "struct S { S(); };\n\
         extern S x __attribute__((init_priority(200)));\n\
         S x;\n\
         extern S x __attribute__((init_priority(300)));\n",
        Some(200),
    ),
    (
        "def_none_then_redecl_attr",
        "struct S { S(); };\n\
         S x;\n\
         extern S x __attribute__((init_priority(300)));\n",
        None,
    ),
    (
        "static_member_override",
        "struct S { S(); };\n\
         struct C { static S m __attribute__((init_priority(200))); };\n\
         S C::m __attribute__((init_priority(300)));\n",
        Some(300),
    ),
    // Non-member variable templates: clang takes init_priority from the
    // pattern's FIRST declaration only.
    (
        "var_template_extern_none_def_300",
        "struct S { S(); };\n\
         template<class T> extern S vt;\n\
         template<class T> S vt __attribute__((init_priority(300))) {};\n\
         S* f() { return &vt<int>; }\n",
        None,
    ),
    (
        "var_template_extern_200_def_none",
        "struct S { S(); };\n\
         template<class T> extern S vt __attribute__((init_priority(200)));\n\
         template<class T> S vt{};\n\
         S* f() { return &vt<int>; }\n",
        Some(200),
    ),
    (
        "var_template_extern_200_def_300",
        "struct S { S(); };\n\
         template<class T> extern S vt __attribute__((init_priority(200)));\n\
         template<class T> S vt __attribute__((init_priority(300))) {};\n\
         S* f() { return &vt<int>; }\n",
        Some(200),
    ),
    (
        "var_template_inherited",
        "struct S { S(); };\n\
         template<class T> S vt __attribute__((init_priority(250))) = S();\n\
         S* f() { return &vt<int>; }\n",
        Some(250),
    ),
    (
        "var_template_explicit_spec_400",
        "struct S { S(); };\n\
         template<class T> S vt __attribute__((init_priority(200))) {};\n\
         template<> S vt<int> __attribute__((init_priority(400))) {};\n\
         S* f() { return &vt<int>; }\n",
        Some(400),
    ),
    (
        "var_template_explicit_spec_none",
        "struct S { S(); };\n\
         template<class T> S vt __attribute__((init_priority(200))) {};\n\
         template<> S vt<int>{};\n\
         S* f() { return &vt<int>; }\n",
        None,
    ),
    (
        "var_template_explicit_spec_redecl",
        "struct S { S(); };\n\
         template<class T> S vt __attribute__((init_priority(200))) {};\n\
         template<> extern S vt<int> __attribute__((init_priority(300)));\n\
         template<> S vt<int> __attribute__((init_priority(400))) {};\n\
         S* f() { return &vt<int>; }\n",
        Some(400),
    ),
    (
        "var_template_pspec_extern_none_def_300",
        "struct S { S(); };\n\
         template<class T> S vt __attribute__((init_priority(200))) {};\n\
         template<class T> extern S vt<T*>;\n\
         template<class T> S vt<T*> __attribute__((init_priority(300))) {};\n\
         S* f() { return &vt<int*>; }\n",
        None,
    ),
    (
        "var_template_pspec_extern_200_def_300",
        "struct S { S(); };\n\
         template<class T> S vt __attribute__((init_priority(150))) {};\n\
         template<class T> extern S vt<T*> __attribute__((init_priority(200)));\n\
         template<class T> S vt<T*> __attribute__((init_priority(300))) {};\n\
         S* f() { return &vt<int*>; }\n",
        Some(200),
    ),
    // Static data members of class templates: pattern chain latest-first
    // overrides the copied in-class attribute on the instantiation;
    // explicit specializations follow their own chain + in-class copy.
    (
        "tmpl_static_member_in200_ool300",
        "struct S { S(); };\n\
         template<class T> struct C { static S m __attribute__((init_priority(200))); };\n\
         template<class T> S C<T>::m __attribute__((init_priority(300)));\n\
         S* f() { return &C<int>::m; }\n",
        Some(300),
    ),
    (
        "tmpl_static_member_in200_ool_none",
        "struct S { S(); };\n\
         template<class T> struct C { static S m __attribute__((init_priority(200))); };\n\
         template<class T> S C<T>::m;\n\
         S* f() { return &C<int>::m; }\n",
        Some(200),
    ),
    (
        "tmpl_static_member_ool_attr",
        "struct S { S(); };\n\
         template<class T> struct C { static S m; };\n\
         template<class T> S C<T>::m __attribute__((init_priority(300)));\n\
         S* f() { return &C<int>::m; }\n",
        Some(300),
    ),
    (
        "tmpl_static_member_in200_espec_400",
        "struct S { S(); };\n\
         template<class T> struct C { static S m __attribute__((init_priority(200))); };\n\
         template<> S C<int>::m __attribute__((init_priority(400))) {};\n\
         S* f() { return &C<int>::m; }\n",
        Some(400),
    ),
    (
        "tmpl_static_member_in200_ool300_espec_none",
        "struct S { S(); };\n\
         template<class T> struct C { static S m __attribute__((init_priority(200))); };\n\
         template<class T> S C<T>::m __attribute__((init_priority(300)));\n\
         template<> S C<int>::m{};\n\
         S* f() { return &C<int>::m; }\n",
        Some(200),
    ),
    (
        "tmpl_static_member_in_none_ool300_espec_none",
        "struct S { S(); };\n\
         template<class T> struct C { static S m; };\n\
         template<class T> S C<T>::m __attribute__((init_priority(300)));\n\
         template<> S C<int>::m{};\n\
         S* f() { return &C<int>::m; }\n",
        None,
    ),
    // Member variable templates: out-of-line definition overrides in-class.
    (
        "mem_var_template_in200_ool300",
        "struct S { S(); };\n\
         template<class T> struct C {\n\
           template<class U> static S m __attribute__((init_priority(200)));\n\
         };\n\
         template<class T> template<class U>\n\
         S C<T>::m __attribute__((init_priority(300))) {};\n\
         S* f() { return &C<int>::m<long>; }\n",
        Some(300),
    ),
    (
        "mem_var_template_in_none_ool300",
        "struct S { S(); };\n\
         template<class T> struct C {\n\
           template<class U> static S m;\n\
         };\n\
         template<class T> template<class U>\n\
         S C<T>::m __attribute__((init_priority(300))) {};\n\
         S* f() { return &C<int>::m<long>; }\n",
        Some(300),
    ),
];

/// WP-4239 (item 3, redeclaration order): `Cg::init_priority` matches both
/// `clang++-22` and `clang++-19` across non-template redeclarations,
/// non-member variable templates (taking `init_priority` solely from the
/// pattern's first declaration, while explicit specializations follow their
/// own redeclaration chain), member variable templates, and static data
/// members of class templates (checking the pattern chain latest-first before
/// an instantiation's copied in-class attribute, while explicit
/// specializations follow their own redeclaration chain).
#[test]
fn wp4239_init_priority_redecl_order() {
    let d = scratch("wp4239-init-prio-redecl");
    let check_ctors = |who: &str, name: &str, ctors: &str, expected: Option<u32>| match expected {
        Some(p) => {
            let needle = format!("i32 {p}, ptr @_GLOBAL__I_{p:06}");
            assert!(ctors.contains(&needle), "{name} {who}: expected `{needle}` in `{ctors}`");
        }
        None => {
            assert!(
                !ctors.contains("@_GLOBAL__I_") && ctors.contains("i32 65535,"),
                "{name} {who}: expected default priority 65535 (no @_GLOBAL__I_*) in `{ctors}`"
            );
        }
    };

    for &(name, src, expected) in WP4239_INIT_PRIORITY_CASES {
        let cpp = format!("{name}.cpp");
        std::fs::write(d.join(&cpp), src).unwrap();
        for (compat, clang_bin) in [(22u32, "clang++-22"), (19u32, "clang++-19")] {
            let ll = format!("{name}_{compat}.ll");
            ok(
                &d,
                &[
                    "-std=c++23",
                    &format!("-fclang-compat={compat}"),
                    "-S",
                    "-emit-llvm",
                    &cpp,
                    "-o",
                    &ll,
                ],
            );
            let ir = std::fs::read_to_string(d.join(&ll)).unwrap();
            let ctors = ir
                .lines()
                .find(|l| l.starts_with("@llvm.global_ctors"))
                .unwrap_or_else(|| panic!("{name} compat={compat}: missing @llvm.global_ctors"));
            check_ctors(&format!("compat={compat}"), name, ctors, expected);
            if has_tool(clang_bin) {
                let r = Command::new(clang_bin)
                    .args(["-std=c++23", "-S", "-emit-llvm", &cpp, "-o", "-"])
                    .current_dir(&d)
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                assert!(r.status.success(), "{clang_bin} failed on {name}");
                let c_ir = String::from_utf8_lossy(&r.stdout);
                let c_ctors = c_ir
                    .lines()
                    .find(|l| l.starts_with("@llvm.global_ctors"))
                    .unwrap_or_else(|| panic!("{name} {clang_bin}: missing @llvm.global_ctors"));
                check_ctors(clang_bin, name, c_ctors, expected);
            }
        }
    }
}

const WP4143_IFACE: &str = r"export module m;
int count = 0;
int bump() { return ++count; }
static int s = bump();
namespace {
int a = bump();
struct AnonBox {
  inline static int am = bump();
};
}
const int c = bump();
static const int sc = bump();
static inline int si = bump();
struct D {
  int v;
  D() : v(bump()) {}
  ~D() { count += 100; }
};
static D sd;
export int ev = bump();
export inline int iv = bump();
export struct Box {
  inline static int sm = bump();
};
export inline int fn_sl() {
  static int sl = bump();
  return sl;
}
int tls_count = 0;
int tls_bump() { return ++tls_count; }
static thread_local int stl = tls_bump();
export inline thread_local int itl = tls_bump();
export thread_local int etl = tls_bump();
export int get_count() { return count; }
export int get_tls_count() { return tls_count; }
export int read_stl() { return stl; }
export int read_all() { return s + a + AnonBox::am + c + sc + si + sd.v; }
export int impl_touch();
";

/// WP-4143: imported named-module internal-linkage variables (`static`,
/// anonymous namespace, `static const`, `static inline`, anonymous-class
/// inline static, non-trivial destructor, `static thread_local`) must not
/// have their dynamic initializers re-emitted or re-run by importers or
/// module implementation units, across all three BMI modes (`--bmi-kind=1`,
/// `--bmi-kind=2`, and `--bmi-kind=2 --bmi-image`).
#[test]
fn wp4143_internal_var_dynamic_inits_across_bmi_modes() {
    let d = scratch("wp4143-bmi-modes");

    // Pure purview interface (no GMF, so `-fkiln-bmi-image` builds and
    // imports a real declaration image) + implementation unit + importer.
    std::fs::write(d.join("m.cppm"), WP4143_IFACE).unwrap();
    std::fs::write(
        d.join("m_impl.cpp"),
        r"module m;
static int impl_s = bump();
namespace { int impl_a = bump(); }
int impl_touch() { return impl_s + impl_a + fn_sl(); }
",
    )
    .unwrap();
    std::fs::write(
        d.join("main.cpp"),
        r#"import m;
extern "C" int printf(const char*, ...);
int main() {
  int x = fn_sl();
  int y = impl_touch();
  int z = fn_sl();
  int t = read_stl() + itl + etl;
  int sink = ev + iv + Box::sm + read_all() + y + t;
  (void)sink;
  printf("count=%d tls=%d sl=%d\n", get_count(), get_tls_count(), x == z);
  return (get_count() == 13 && get_tls_count() == 3 && x == z) ? 0 : 1;
}
"#,
    )
    .unwrap();

    for (tag, flags) in [
        ("k1", vec!["-fkiln-bmi-kind=1"]),
        ("k2", vec!["-fkiln-bmi-kind=2"]),
        ("img", vec!["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ] {
        let pcm = format!("m_{tag}.pcm");
        let mo = format!("m_{tag}.o");
        let io = format!("m_impl_{tag}.o");
        let uo = format!("main_{tag}.o");
        let exe = format!("prog_{tag}");
        let mflag = format!("-fmodule-file=m={pcm}");

        let mut pre_args = vec!["-v"];
        pre_args.extend(flags.iter().copied());
        pre_args.extend(["--precompile", "m.cppm", "-o", &pcm]);
        let pre = kiln(&d, &pre_args);
        assert_eq!(pre.code, 0, "{tag} precompile:\n{}", pre.stderr);
        if tag == "img" {
            assert!(
                pre.stderr.contains("with a declaration image of "),
                "expected real BMI image for m.cppm:\n{}",
                pre.stderr
            );
        }

        let mut obj_args = flags.clone();
        obj_args.extend(["-c", &pcm, "-o", &mo]);
        ok(&d, &obj_args);

        let mut impl_args = flags.clone();
        impl_args.extend(["-c", &mflag, "m_impl.cpp", "-o", &io]);
        ok(&d, &impl_args);

        let mut main_args = vec!["-v"];
        main_args.extend(flags.iter().copied());
        main_args.extend(["-c", &mflag, "main.cpp", "-o", &uo]);
        let imp = kiln(&d, &main_args);
        assert_eq!(imp.code, 0, "{tag} main:\n{}", imp.stderr);
        if tag == "img" {
            assert!(
                imp.stderr.contains("imported 'm' from its declaration image"),
                "expected importer to read BMI image:\n{}",
                imp.stderr
            );
        }

        ok(&d, &[&mo, &io, &uo, "-o", &exe]);
        let run = Command::new(d.join(&exe)).output().unwrap();
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success(), "{tag} failed: stdout={stdout:?}");
        assert_eq!(stdout.trim(), "count=13 tls=3 sl=1", "{tag}");
    }
}

/// WP-4143: GMF internal-linkage variables and purview internal structured
/// bindings initialize once when only imported, and GMF shared headers
/// initialize once per TU that `#include`s them (matching clang 22).
#[test]
fn wp4143_gmf_shared_header_and_structured_bindings() {
    let d = scratch("wp4143-gmf-sb");

    std::fs::write(
        d.join("gmf.h"),
        r#"#pragma once
extern "C" int puts(const char*);
static int gmf_s = (puts("gmf_s"), 1);
namespace { int gmf_a = (puts("gmf_a"), 2); }
const int gmf_c = (puts("gmf_c"), 3);
"#,
    )
    .unwrap();
    std::fs::write(
        d.join("mg.cppm"),
        r#"module;
#include "gmf.h"
export module mg;
struct Pair { int a, b; };
int sb_count = 0;
Pair mk(const char* s) { puts(s); ++sb_count; return {1, 2}; }
static auto [bx, by] = mk("sb_s");
namespace { auto [ax, ay] = mk("sb_a"); }
export int get_sb() { return sb_count; }
"#,
    )
    .unwrap();
    std::fs::write(
        d.join("mg_imp_only.cpp"),
        "import mg;\nint main() { return get_sb() == 2 ? 0 : 1; }\n",
    )
    .unwrap();
    std::fs::write(
        d.join("mg_imp_inc.cpp"),
        "import mg;\n#include \"gmf.h\"\nint main() { return (get_sb() == 2 && gmf_s == 1) ? 0 : 1; }\n",
    )
    .unwrap();
    ok(&d, &["--precompile", "mg.cppm", "-o", "mg.pcm"]);
    ok(&d, &["-c", "mg.pcm", "-o", "mg.o"]);
    ok(&d, &["-c", "-fmodule-file=mg=mg.pcm", "mg_imp_only.cpp", "-o", "mg_imp_only.o"]);
    ok(&d, &["-c", "-fmodule-file=mg=mg.pcm", "mg_imp_inc.cpp", "-o", "mg_imp_inc.o"]);
    ok(&d, &["mg.o", "mg_imp_only.o", "-o", "prog_gmf_only"]);
    ok(&d, &["mg.o", "mg_imp_inc.o", "-o", "prog_gmf_inc"]);

    let out_only = Command::new(d.join("prog_gmf_only")).output().unwrap();
    assert!(out_only.status.success());
    let lines_only: Vec<&str> = std::str::from_utf8(&out_only.stdout).unwrap().lines().collect();
    assert_eq!(lines_only, vec!["gmf_s", "gmf_a", "gmf_c", "sb_s", "sb_a"]);

    let out_included = Command::new(d.join("prog_gmf_inc")).output().unwrap();
    assert!(out_included.status.success());
    let lines_inc: Vec<&str> = std::str::from_utf8(&out_included.stdout).unwrap().lines().collect();
    assert_eq!(lines_inc.iter().filter(|&&l| l == "gmf_s").count(), 2, "{lines_inc:?}");
    assert_eq!(lines_inc.iter().filter(|&&l| l == "gmf_a").count(), 2, "{lines_inc:?}");
    assert_eq!(lines_inc.iter().filter(|&&l| l == "gmf_c").count(), 2, "{lines_inc:?}");
    assert_eq!(lines_inc.iter().filter(|&&l| l == "sb_s").count(), 1, "{lines_inc:?}");
    assert_eq!(lines_inc.iter().filter(|&&l| l == "sb_a").count(), 1, "{lines_inc:?}");
}

/// WP-4143: module partitions initialize their internal-linkage variables
/// once across all three BMI modes (`--bmi-kind=1`, `--bmi-kind=2`, and
/// `--bmi-kind=2 --bmi-image`).
#[test]
fn wp4143_partitions_inits_across_bmi_modes() {
    let d = scratch("wp4143-part");

    std::fs::write(
        d.join("p_part.cppm"),
        r"export module pp:part;
int pc = 0;
int pb() { return ++pc; }
static int ps = pb();
namespace { int pa = pb(); }
export int get_pc() { return pc; }
export int get_ps() { return ps + pa; }
",
    )
    .unwrap();
    std::fs::write(
        d.join("p_impl.cppm"),
        r"module pp:impl;
import :part;
static int pis = pb();
int get_pis() { return pis; }
",
    )
    .unwrap();
    std::fs::write(
        d.join("p_prim.cppm"),
        r"export module pp;
export import :part;
import :impl;
static int pms = pb();
export int get_all() { return get_pc() * 100 + get_ps() + get_pis() + pms; }
",
    )
    .unwrap();
    std::fs::write(
        d.join("p_main.cpp"),
        "import pp;\nint main() { return get_all() == 410 ? 0 : 1; }\n",
    )
    .unwrap();
    for (tag, flags) in [
        ("k1", vec!["-fkiln-bmi-kind=1"]),
        ("k2", vec!["-fkiln-bmi-kind=2"]),
        ("img", vec!["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ] {
        let part_pcm = format!("pp_part_{tag}.pcm");
        let impl_pcm = format!("pp_impl_{tag}.pcm");
        let prim_pcm = format!("pp_{tag}.pcm");
        let f_part = format!("-fmodule-file=pp:part={part_pcm}");
        let f_impl = format!("-fmodule-file=pp:impl={impl_pcm}");
        let f_prim = format!("-fmodule-file=pp={prim_pcm}");

        let run_k = |extra: &[&str]| {
            let mut a = flags.clone();
            a.extend_from_slice(extra);
            ok(&d, &a);
        };
        run_k(&["--precompile", "p_part.cppm", "-o", &part_pcm]);
        run_k(&["-c", &part_pcm, "-o", &format!("pp_part_{tag}.o")]);
        run_k(&["--precompile", &f_part, "p_impl.cppm", "-o", &impl_pcm]);
        run_k(&["-c", &f_part, &impl_pcm, "-o", &format!("pp_impl_{tag}.o")]);
        run_k(&["--precompile", &f_part, &f_impl, "p_prim.cppm", "-o", &prim_pcm]);
        run_k(&["-c", &f_part, &f_impl, &prim_pcm, "-o", &format!("pp_{tag}.o")]);
        run_k(&["-c", &f_prim, &f_part, &f_impl, "p_main.cpp", "-o", &format!("pp_main_{tag}.o")]);
        ok(
            &d,
            &[
                &format!("pp_part_{tag}.o"),
                &format!("pp_impl_{tag}.o"),
                &format!("pp_{tag}.o"),
                &format!("pp_main_{tag}.o"),
                "-o",
                &format!("prog_pp_{tag}"),
            ],
        );
        let st = Command::new(d.join(format!("prog_pp_{tag}"))).status().unwrap();
        assert!(st.success(), "partitions {tag}: {st}");
    }
}

/// WP-4143: a header unit imported only transitively through a named module
/// runs its internal-linkage dynamic initializers once via that module's
/// `_ZGIW`; a TU that also directly imports the header unit runs its own
/// copy as well (matching clang 22).
#[test]
fn wp4143_header_unit_indirect_vs_direct_inits() {
    let d = scratch("wp4143-hu");

    std::fs::write(
        d.join("hu.h"),
        r#"#pragma once
extern "C" int puts(const char*);
static int hu_s = (puts("hu_s"), 1);
inline int hu_i = (puts("hu_i"), 2);
"#,
    )
    .unwrap();
    std::fs::write(
        d.join("mh.cppm"),
        "export module mh;\nexport import \"hu.h\";\nexport int get_mh() { return hu_i; }\n",
    )
    .unwrap();
    std::fs::write(
        d.join("mh_ind.cpp"),
        "import mh;\nint main() { return get_mh() == 2 ? 0 : 1; }\n",
    )
    .unwrap();
    std::fs::write(
        d.join("mh_dir.cpp"),
        "import mh;\nimport \"hu.h\";\nint main() { return get_mh() == 2 ? 0 : 1; }\n",
    )
    .unwrap();
    ok(&d, &["-fmodule-header", "hu.h", "-o", "hu.pcm"]);
    ok(&d, &["--precompile", "-fmodule-file=hu.pcm", "mh.cppm", "-o", "mh.pcm"]);
    ok(&d, &["-c", "-fmodule-file=hu.pcm", "mh.pcm", "-o", "mh.o"]);
    ok(
        &d,
        &["-c", "-fmodule-file=mh=mh.pcm", "-fmodule-file=hu.pcm", "mh_ind.cpp", "-o", "mh_ind.o"],
    );
    ok(
        &d,
        &["-c", "-fmodule-file=mh=mh.pcm", "-fmodule-file=hu.pcm", "mh_dir.cpp", "-o", "mh_dir.o"],
    );
    ok(&d, &["mh.o", "mh_ind.o", "-o", "prog_mh_ind"]);
    ok(&d, &["mh.o", "mh_dir.o", "-o", "prog_mh_dir"]);

    let out_indirect = Command::new(d.join("prog_mh_ind")).output().unwrap();
    assert!(out_indirect.status.success());
    let l_ind: Vec<&str> = std::str::from_utf8(&out_indirect.stdout).unwrap().lines().collect();
    assert_eq!(l_ind.iter().filter(|&&l| l == "hu_s").count(), 1, "{l_ind:?}");
    assert_eq!(l_ind.iter().filter(|&&l| l == "hu_i").count(), 1, "{l_ind:?}");

    let out_direct = Command::new(d.join("prog_mh_dir")).output().unwrap();
    assert!(out_direct.status.success());
    let l_dir: Vec<&str> = std::str::from_utf8(&out_direct.stdout).unwrap().lines().collect();
    assert_eq!(l_dir.iter().filter(|&&l| l == "hu_s").count(), 2, "{l_dir:?}");
    assert_eq!(l_dir.iter().filter(|&&l| l == "hu_i").count(), 1, "{l_dir:?}");
}

fn clang22_ok(dir: &Path, args: &[&str]) {
    let o = Command::new("clang++-22")
        .arg("-std=c++20")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(o.status.success(), "clang++-22 {args:?}:\n{}", String::from_utf8_lossy(&o.stderr));
}

/// WP-4143: bidirectional mixed links between `kiln++` and `clang++-22`
/// objects for named-module interfaces, implementation units, and importers
/// with internal-linkage dynamic initializers.
#[test]
fn wp4143_mixed_link_interface_with_clang22() {
    let probe = Command::new("clang++-22").arg("--version").output();
    if !probe.is_ok_and(|o| o.status.success()) {
        eprintln!("SKIP wp4143_mixed_link_interface_with_clang22: clang++-22 not available");
        return;
    }

    let d = scratch("wp4143-clang22-mix-iface");

    std::fs::write(
        d.join("m.cppm"),
        r#"module;
extern "C" int puts(const char*);
export module m;
int count = 0;
int bump() { return ++count; }
static int s = (puts("init s"), bump());
namespace { int a = (puts("init a"), bump()); }
const int c = (puts("init c"), bump());
static const int sc = (puts("init sc"), bump());
static inline int si = (puts("init si"), bump());
export inline int iv = (puts("init iv"), bump());
export inline int fn_sl() {
  static int sl = (puts("init sl"), bump());
  return sl;
}
export int get() { return count; }
export int touch_impl();
"#,
    )
    .unwrap();
    std::fs::write(
        d.join("m_impl.cpp"),
        r#"module;
extern "C" int puts(const char*);
module m;
static int impl_s = (puts("init impl_s"), bump());
int touch_impl() { return impl_s + fn_sl(); }
"#,
    )
    .unwrap();
    std::fs::write(
        d.join("main.cpp"),
        r#"import m;
extern "C" int printf(const char*, ...);
int main() {
  int x = fn_sl();
  int y = touch_impl();
  int z = fn_sl();
  printf("count=%d iv=%d sl=%d y=%d\n", get(), iv, x == z, y > 0);
  return (get() == 8 && x == z) ? 0 : 1;
}
"#,
    )
    .unwrap();

    ok(&d, &["--precompile", "m.cppm", "-o", "m_k.pcm"]);
    ok(&d, &["-c", "m_k.pcm", "-o", "m_k.o"]);
    ok(&d, &["-c", "-fmodule-file=m=m_k.pcm", "m_impl.cpp", "-o", "m_impl_k.o"]);
    ok(&d, &["-c", "-fmodule-file=m=m_k.pcm", "main.cpp", "-o", "main_k.o"]);

    clang22_ok(&d, &["--precompile", "m.cppm", "-o", "m_c.pcm"]);
    clang22_ok(&d, &["-c", "m_c.pcm", "-o", "m_c.o"]);
    clang22_ok(&d, &["-c", "-fmodule-file=m=m_c.pcm", "m_impl.cpp", "-o", "m_impl_c.o"]);
    clang22_ok(&d, &["-c", "-fmodule-file=m=m_c.pcm", "main.cpp", "-o", "main_c.o"]);

    for (label, objs) in [
        ("kiln-iface_c22-impl_c22-main", ["m_k.o", "m_impl_c.o", "main_c.o"]),
        ("c22-iface_kiln-impl_kiln-main", ["m_c.o", "m_impl_k.o", "main_k.o"]),
        ("kiln-iface_kiln-impl_c22-main", ["m_k.o", "m_impl_k.o", "main_c.o"]),
        ("c22-iface_c22-impl_kiln-main", ["m_c.o", "m_impl_c.o", "main_k.o"]),
    ] {
        let exe = format!("mix_{label}");
        ok(&d, &[objs[0], objs[1], objs[2], "-o", &exe]);
        let run = Command::new(d.join(&exe)).output().unwrap();
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success(), "{label}: stdout={stdout:?}");
        for marker in [
            "init s",
            "init a",
            "init c",
            "init sc",
            "init si",
            "init iv",
            "init impl_s",
            "init sl",
        ] {
            assert_eq!(
                stdout.lines().filter(|&l| l == marker).count(),
                1,
                "{label}: expected '{marker}' once in:\n{stdout}"
            );
        }
        assert!(stdout.contains("count=8 iv=1 sl=1 y=1"), "{label}:\n{stdout}");
    }
}

/// WP-4143: bidirectional mixed links between `kiln++` and `clang++-22`
/// objects for module partitions, primary interface, and importer.
#[test]
fn wp4143_mixed_link_partitions_with_clang22() {
    let probe = Command::new("clang++-22").arg("--version").output();
    if !probe.is_ok_and(|o| o.status.success()) {
        eprintln!("SKIP wp4143_mixed_link_partitions_with_clang22: clang++-22 not available");
        return;
    }

    let d = scratch("wp4143-clang22-mix-part");

    std::fs::write(
        d.join("mp_part.cppm"),
        r"export module mp:part;
int pc = 0;
int pb() { return ++pc; }
static int ps = pb();
namespace { int pa = pb(); }
export int get_pc() { return pc; }
export int get_ps() { return ps + pa; }
",
    )
    .unwrap();
    std::fs::write(
        d.join("mp.cppm"),
        r"export module mp;
export import :part;
static int pms = pb();
export int get_mp() { return get_pc(); }
",
    )
    .unwrap();
    std::fs::write(
        d.join("mp_main.cpp"),
        "import mp;\nint main() { return get_mp() == 3 ? 0 : 1; }\n",
    )
    .unwrap();

    ok(&d, &["--precompile", "mp_part.cppm", "-o", "mp_part_k.pcm"]);
    ok(&d, &["-c", "mp_part_k.pcm", "-o", "mp_part_k.o"]);
    ok(&d, &["--precompile", "-fmodule-file=mp:part=mp_part_k.pcm", "mp.cppm", "-o", "mp_k.pcm"]);
    ok(&d, &["-c", "-fmodule-file=mp:part=mp_part_k.pcm", "mp_k.pcm", "-o", "mp_k.o"]);
    ok(
        &d,
        &[
            "-c",
            "-fmodule-file=mp=mp_k.pcm",
            "-fmodule-file=mp:part=mp_part_k.pcm",
            "mp_main.cpp",
            "-o",
            "mp_main_k.o",
        ],
    );

    clang22_ok(&d, &["--precompile", "mp_part.cppm", "-o", "mp_part_c.pcm"]);
    clang22_ok(&d, &["-c", "mp_part_c.pcm", "-o", "mp_part_c.o"]);
    clang22_ok(
        &d,
        &["--precompile", "-fmodule-file=mp:part=mp_part_c.pcm", "mp.cppm", "-o", "mp_c.pcm"],
    );
    clang22_ok(&d, &["-c", "-fmodule-file=mp:part=mp_part_c.pcm", "mp_c.pcm", "-o", "mp_c.o"]);
    clang22_ok(
        &d,
        &[
            "-c",
            "-fmodule-file=mp=mp_c.pcm",
            "-fmodule-file=mp:part=mp_part_c.pcm",
            "mp_main.cpp",
            "-o",
            "mp_main_c.o",
        ],
    );

    for (label, objs) in [
        ("kiln-part_c22-prim_kiln-main", ["mp_part_k.o", "mp_c.o", "mp_main_k.o"]),
        ("c22-part_kiln-prim_c22-main", ["mp_part_c.o", "mp_k.o", "mp_main_c.o"]),
    ] {
        let exe = format!("mix_mp_{label}");
        ok(&d, &[objs[0], objs[1], objs[2], "-o", &exe]);
        let st = Command::new(d.join(&exe)).status().unwrap();
        assert!(st.success(), "{label}: {st}");
    }
}

/// WP-4165: the common `static int s = bump(); export int get() { return s; }`
/// shape initializes `s` once in the module interface unit (not re-run in
/// importers or module implementation units) across all three BMI modes
/// (`--bmi-kind=1`, `--bmi-kind=2`, and `--bmi-kind=2 --bmi-image`).
#[test]
fn wp4165_static_getter_once_across_bmi_modes() {
    let d = scratch("wp4165-static-getter");

    std::fs::write(
        d.join("m.cppm"),
        r"export module sg;
int count = 0;
int bump() { return ++count; }
static int s = bump();
export int get() { return s; }
export int get_count() { return count; }
export int impl_touch();
",
    )
    .unwrap();
    std::fs::write(d.join("m_impl.cpp"), "module sg;\nint impl_touch() { return get(); }\n")
        .unwrap();
    std::fs::write(
        d.join("main.cpp"),
        r#"import sg;
extern "C" int printf(const char*, ...);
int main() {
  int a = get();
  int b = impl_touch();
  int c = get_count();
  printf("%d %d %d\n", a, b, c);
  return (a == 1 && b == 1 && c == 1) ? 0 : 1;
}
"#,
    )
    .unwrap();

    for (tag, flags) in [
        ("k1", vec!["-fkiln-bmi-kind=1"]),
        ("k2", vec!["-fkiln-bmi-kind=2"]),
        ("img", vec!["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ] {
        let pcm = format!("sg_{tag}.pcm");
        let mo = format!("sg_{tag}.o");
        let io = format!("sg_impl_{tag}.o");
        let uo = format!("main_{tag}.o");
        let exe = format!("prog_{tag}");
        let mflag = format!("-fmodule-file=sg={pcm}");

        let mut pre_args = vec!["-v"];
        pre_args.extend(flags.iter().copied());
        pre_args.extend(["--precompile", "m.cppm", "-o", &pcm]);
        let pre = kiln(&d, &pre_args);
        assert_eq!(pre.code, 0, "{tag} precompile:\n{}", pre.stderr);
        if tag == "img" {
            assert!(
                pre.stderr.contains("with a declaration image of "),
                "expected real BMI image for m.cppm:\n{}",
                pre.stderr
            );
        }

        let mut obj_args = flags.clone();
        obj_args.extend(["-c", &pcm, "-o", &mo]);
        ok(&d, &obj_args);

        let mut impl_args = flags.clone();
        impl_args.extend(["-c", &mflag, "m_impl.cpp", "-o", &io]);
        ok(&d, &impl_args);

        let mut main_args = vec!["-v"];
        main_args.extend(flags.iter().copied());
        main_args.extend(["-c", &mflag, "main.cpp", "-o", &uo]);
        let imp = kiln(&d, &main_args);
        assert_eq!(imp.code, 0, "{tag} main:\n{}", imp.stderr);
        if tag == "img" {
            assert!(
                imp.stderr.contains("imported 'sg' from its declaration image"),
                "expected importer to read BMI image:\n{}",
                imp.stderr
            );
        }

        ok(&d, &[&mo, &io, &uo, "-o", &exe]);
        let run = Command::new(d.join(&exe)).output().unwrap();
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success(), "{tag} failed: stdout={stdout:?}");
        assert_eq!(stdout.trim(), "1 1 1", "{tag}");
    }
}

/// Cases for [`wp4165_alias_to_imported_deferred_matches_clang`]:
/// `(file stem, source, expect_accept)`.
const WP4165_ALIAS_CASES: &[(&str, &str, bool)] = &[
    (
        "named_inl_after_unused",
        "import ma;\nextern int a __attribute__((alias(\"_ZW2ma9inl_const\")));\n",
        false,
    ),
    (
        "named_inl_before_unused",
        "extern int a __attribute__((alias(\"_ZW2ma9inl_const\")));\nimport ma;\n",
        false,
    ),
    (
        "named_stat_after_unused",
        "import ma;\nextern int a __attribute__((alias(\"ma_stat_v\")));\n",
        false,
    ),
    (
        "named_stat_before_unused",
        "extern int a __attribute__((alias(\"ma_stat_v\")));\nimport ma;\n",
        false,
    ),
    (
        "named_fn_after_unused",
        "import ma;\nextern int a() __attribute__((alias(\"_ZW2ma6inl_fnv\")));\n",
        false,
    ),
    (
        "named_fn_before_unused",
        "extern int a() __attribute__((alias(\"_ZW2ma6inl_fnv\")));\nimport ma;\n",
        false,
    ),
    (
        "trans_hu_stat_dyn_unused",
        "import ma;\nextern int a __attribute__((alias(\"_ZL12thu_stat_dyn\")));\n",
        true,
    ),
    (
        "trans_hu_dtor_unused",
        "import ma;\nextern int a __attribute__((alias(\"_ZL15thu_dtor_unused\")));\n",
        true,
    ),
    (
        "trans_hu_used_unused",
        "import ma;\nextern int a __attribute__((alias(\"_ZL15thu_used_unused\")));\n",
        true,
    ),
    (
        "named_inl_odr_used_before",
        "import ma;\nconst int* p = &inl_const;\nextern int a __attribute__((alias(\"_ZW2ma9inl_const\")));\n",
        true,
    ),
    (
        "named_inl_odr_used_after",
        "import ma;\nextern int a __attribute__((alias(\"_ZW2ma9inl_const\")));\nconst int* p = &inl_const;\n",
        true,
    ),
    (
        "named_fn_odr_used",
        "import ma;\nint g() { return inl_fn(); }\nextern int a() __attribute__((alias(\"_ZW2ma6inl_fnv\")));\n",
        true,
    ),
    (
        "gmf_shared_header",
        "#include \"shared.h\"\nimport ma;\nextern int a1 __attribute__((alias(\"shared_inl\")));\nextern int a2 __attribute__((alias(\"_ZL11shared_stat\")));\n",
        true,
    ),
    (
        "direct_hu_inl_and_stat",
        "import \"thu.h\";\nextern int a1 __attribute__((alias(\"thu_inl\")));\nextern int a2 __attribute__((alias(\"_ZL8thu_stat\")));\n",
        true,
    ),
    // F1 accept shapes: global-module non-internal inline entities (GMF header
    // and extern "C"/"C++" linkage specs in the module) + constant-initialized
    // transitive header-unit static, for both alias and ifunc.
    (
        "gmf_only_fn_alias",
        "import ma;\nextern \"C\" int a() __attribute__((alias(\"_Z6gmf_fnv\")));\n",
        true,
    ),
    (
        "gmf_only_fn_ifunc",
        "import ma;\nextern \"C\" int a() __attribute__((ifunc(\"_Z7gmf_resv\")));\n",
        true,
    ),
    ("gmf_only_var_alias", "import ma;\nextern int a __attribute__((alias(\"gmf_var\")));\n", true),
    (
        "extern_c_fn_alias",
        "import ma;\nextern \"C\" int a() __attribute__((alias(\"c_fn\")));\n",
        true,
    ),
    (
        "extern_c_fn_ifunc",
        "import ma;\nextern \"C\" int a() __attribute__((ifunc(\"c_res\")));\n",
        true,
    ),
    ("extern_c_var_alias", "import ma;\nextern int a __attribute__((alias(\"c_var\")));\n", true),
    (
        "extern_cpp_fn_alias",
        "import ma;\nextern \"C\" int a() __attribute__((alias(\"_Z6cpp_fnv\")));\n",
        true,
    ),
    (
        "extern_cpp_fn_ifunc",
        "import ma;\nextern \"C\" int a() __attribute__((ifunc(\"_Z7cpp_resv\")));\n",
        true,
    ),
    (
        "extern_cpp_var_alias",
        "import ma;\nextern int a __attribute__((alias(\"cpp_var\")));\n",
        true,
    ),
    (
        "trans_hu_const_stat_alias",
        "import ma;\nextern int a __attribute__((alias(\"_ZL8thu_stat\")));\n",
        true,
    ),
];

const WP4165_SHARED_H: &str = "#pragma once\n\
    inline int shared_inl = 10;\nstatic int shared_stat = 20;\n\
    inline int gmf_fn() { return 1; }\ninline void* gmf_res() { return nullptr; }\n\
    inline int gmf_var = 2;\n";

const WP4165_THU_H: &str = "#pragma once\nint thu_ext();\n\
    struct ThuDtor { constexpr ThuDtor(int x) : v(x) {} ~ThuDtor() {} int v; };\n\
    inline int thu_inl = 42;\nstatic int thu_stat = 9;\n\
    static int thu_stat_dyn = thu_ext();\n\
    static ThuDtor thu_dtor_unused{5};\n\
    static int thu_used_unused __attribute__((used)) = 11;\n";

const WP4165_MA_CPPM: &str = "module;\n#include \"shared.h\"\nexport module ma;\n\
    import \"thu.h\";\nexport inline int inl_const = 42;\n\
    static int stat_v asm(\"ma_stat_v\") = 3;\nexport inline int inl_fn() { return 5; }\n\
    extern \"C\" inline int c_fn() { return 3; }\n\
    extern \"C\" inline void* c_res() { return nullptr; }\n\
    extern \"C\" inline int c_var = 5;\n\
    extern \"C++\" inline int cpp_fn() { return 4; }\n\
    extern \"C++\" inline void* cpp_res() { return nullptr; }\n\
    extern \"C++\" inline int cpp_var = 6;\n\
    export int ma_touch() { return shared_inl + shared_stat + stat_v + thu_inl; }\n";

/// WP-4165: GNU `__attribute__((alias(...)))` / `ifunc` targeting unused
/// imported named-module deferred variables/functions attached to the named
/// module or having internal linkage is rejected as undefined unless odr-used
/// or merged into unit 0; global-module non-internal inline entities (GMF and
/// `extern "C"` / `extern "C++"`) and header-unit statics (constant, dynamic,
/// non-trivial destructor, and `used`) are accepted, matching clang 19 and 22.
#[test]
fn wp4165_alias_to_imported_deferred_matches_clang() {
    let dir = scratch("wp4165-alias-imported");

    std::fs::write(dir.join("shared.h"), WP4165_SHARED_H).unwrap();
    std::fs::write(dir.join("thu.h"), WP4165_THU_H).unwrap();
    std::fs::write(dir.join("ma.cppm"), WP4165_MA_CPPM).unwrap();
    for (name, src, _) in WP4165_ALIAS_CASES {
        std::fs::write(dir.join(format!("{name}.cpp")), src).unwrap();
    }

    for (tag, flags) in [
        ("k1", vec!["-fkiln-bmi-kind=1"]),
        ("k2", vec!["-fkiln-bmi-kind=2"]),
        ("img", vec!["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ] {
        let hu_pcm = format!("thu_{tag}.pcm");
        let ma_pcm = format!("ma_{tag}.pcm");
        let f_hu = format!("-fmodule-file={hu_pcm}");
        let f_ma = format!("-fmodule-file=ma={ma_pcm}");

        let mut hu_args = flags.clone();
        hu_args.extend(["-fmodule-header=user", "thu.h", "-o", &hu_pcm]);
        ok(&dir, &hu_args);

        let mut ma_args = flags.clone();
        ma_args.extend(["--precompile", &f_hu, "ma.cppm", "-o", &ma_pcm]);
        ok(&dir, &ma_args);

        for (name, _, expect_accept) in WP4165_ALIAS_CASES {
            let src = format!("{name}.cpp");
            let obj = format!("{name}_{tag}.o");
            let mut case_args = flags.clone();
            case_args.extend(["-c", &f_ma, &f_hu, &src, "-o", &obj]);
            let res = kiln(&dir, &case_args);
            if *expect_accept {
                assert_eq!(res.code, 0, "{tag} {name} should accept:\n{}", res.stderr);
            } else {
                assert_ne!(res.code, 0, "{tag} {name} should reject, but succeeded");
                assert!(
                    res.stderr.contains("alias must point to a defined variable or function"),
                    "{tag} {name} unexpected stderr:\n{}",
                    res.stderr
                );
            }
        }
    }

    // Cross-check every case against clang++-22 (and clang++-19 if present).
    for cc in ["clang++-22", "clang++-19"] {
        if Command::new(cc)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_err()
        {
            continue;
        }
        let hu_pcm = format!("thu_{cc}.pcm");
        let ma_pcm = format!("ma_{cc}.pcm");
        let f_hu = format!("-fmodule-file={hu_pcm}");
        let f_ma = format!("-fmodule-file=ma={ma_pcm}");

        let run_cc = |args: &[&str]| {
            Command::new(cc)
                .arg("-std=c++20")
                .arg("-Wno-experimental-header-units")
                .args(args)
                .current_dir(&dir)
                .stdin(Stdio::null())
                .output()
                .unwrap()
        };
        let o1 = run_cc(&["-fmodule-header=user", "thu.h", "-o", &hu_pcm]);
        assert!(o1.status.success(), "{cc} thu.h:\n{}", String::from_utf8_lossy(&o1.stderr));
        let o2 = run_cc(&["--precompile", &f_hu, "ma.cppm", "-o", &ma_pcm]);
        assert!(o2.status.success(), "{cc} ma.cppm:\n{}", String::from_utf8_lossy(&o2.stderr));

        for (name, _, expect_accept) in WP4165_ALIAS_CASES {
            let src = format!("{name}.cpp");
            let obj = format!("{name}_{cc}.o");
            let out = run_cc(&["-c", &f_ma, &f_hu, &src, "-o", &obj]);
            assert_eq!(
                out.status.success(),
                *expect_accept,
                "{cc} {name} verdict mismatch:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

/// WP-4165: `export import "inner.h";` inside a header unit is accepted and
/// re-exports declarations, macros, and dynamic initializers across all three
/// BMI modes (matching clang 19 and 22), while ordinary `export` declarations
/// inside a header unit remain rejected.
#[test]
fn wp4165_header_unit_export_import_across_bmi_modes() {
    let d = scratch("wp4165-hu-export-import");

    std::fs::write(
        d.join("inner.h"),
        r"#pragma once
#define INNER_M 42
inline int inner_cnt = 0;
inline int inner_bump() { return ++inner_cnt; }
static int inner_s = inner_bump();
inline int get_inner_s() { return inner_s; }
",
    )
    .unwrap();
    std::fs::write(
        d.join("outer.h"),
        r#"#pragma once
export import "inner.h";
inline int outer_val() { return get_inner_s() + INNER_M; }
"#,
    )
    .unwrap();
    std::fs::write(d.join("bad.h"), "export inline int bad_fn() { return 1; }\n").unwrap();
    std::fs::write(
        d.join("main.cpp"),
        r#"import "outer.h";
extern "C" int printf(const char*, ...);
int main() {
  printf("cnt=%d s=%d outer=%d m=%d\n", inner_cnt, get_inner_s(), outer_val(), INNER_M);
  return (inner_cnt == 1 && get_inner_s() == 1 && outer_val() == 43 && INNER_M == 42) ? 0 : 1;
}
"#,
    )
    .unwrap();

    // Ordinary `export` declaration inside a header unit stays rejected.
    let bad = kiln(&d, &["-fmodule-header=user", "bad.h", "-o", "bad.pcm"]);
    assert_ne!(bad.code, 0, "expected ordinary export decl in header unit to fail");
    assert!(
        bad.stderr.contains("export declaration can only be used within a module interface"),
        "unexpected stderr for bad.h:\n{}",
        bad.stderr
    );

    for (tag, flags) in [
        ("k1", vec!["-fkiln-bmi-kind=1"]),
        ("k2", vec!["-fkiln-bmi-kind=2"]),
        ("img", vec!["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ] {
        let in_pcm = format!("inner_{tag}.pcm");
        let out_pcm = format!("outer_{tag}.pcm");
        let f_in = format!("-fmodule-file={in_pcm}");
        let f_out = format!("-fmodule-file={out_pcm}");
        let obj = format!("main_{tag}.o");
        let exe = format!("prog_{tag}");

        let mut in_args = flags.clone();
        in_args.extend(["-fmodule-header=user", "inner.h", "-o", &in_pcm]);
        ok(&d, &in_args);

        let mut out_args = flags.clone();
        out_args.extend(["-fmodule-header=user", &f_in, "outer.h", "-o", &out_pcm]);
        ok(&d, &out_args);

        let mut main_args = flags.clone();
        main_args.extend(["-c", &f_out, &f_in, "main.cpp", "-o", &obj]);
        ok(&d, &main_args);

        ok(&d, &[&obj, "-o", &exe]);
        let run = Command::new(d.join(&exe)).output().unwrap();
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success(), "{tag} failed: stdout={stdout:?}");
        assert_eq!(stdout.trim(), "cnt=1 s=1 outer=43 m=42", "{tag}");
    }

    // Cross-check against clang++-22 and clang++-19.
    for cc in ["clang++-22", "clang++-19"] {
        if Command::new(cc)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_err()
        {
            continue;
        }
        let in_pcm = format!("inner_{cc}.pcm");
        let out_pcm = format!("outer_{cc}.pcm");
        let f_in = format!("-fmodule-file={in_pcm}");
        let f_out = format!("-fmodule-file={out_pcm}");
        let exe = format!("prog_{cc}");
        let run_cc = |args: &[&str]| {
            Command::new(cc)
                .arg("-std=c++20")
                .arg("-Wno-experimental-header-units")
                .args(args)
                .current_dir(&d)
                .stdin(Stdio::null())
                .output()
                .unwrap()
        };
        let o1 = run_cc(&["-fmodule-header=user", "inner.h", "-o", &in_pcm]);
        assert!(o1.status.success(), "{cc} inner.h:\n{}", String::from_utf8_lossy(&o1.stderr));
        let o2 = run_cc(&["-fmodule-header=user", &f_in, "outer.h", "-o", &out_pcm]);
        assert!(o2.status.success(), "{cc} outer.h:\n{}", String::from_utf8_lossy(&o2.stderr));
        let o3 = run_cc(&[&f_out, &f_in, "main.cpp", "-o", &exe]);
        assert!(o3.status.success(), "{cc} main.cpp:\n{}", String::from_utf8_lossy(&o3.stderr));
        let run = Command::new(d.join(&exe)).output().unwrap();
        assert!(run.status.success());
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "cnt=1 s=1 outer=43 m=42", "{cc}");
    }
}

const WP4237_IFACE_SRC: &str = "\
export module m;
export using AS = struct { int x; int g(); };
int AS::g() { return x + 1; }
export void t7(AS) {}
export using AE = enum { a = 3 };
export int t8(AE e) { return static_cast<int>(e); }
using MS = struct { int y; };
void t9(MS) {}
export void call_t9() { t9(MS{1}); }
template <class T> struct Box {};
export void call_internal();
module :private;
using CL = const struct { int z; };
void t_cl(CL) {}
using P = struct { int z; } *;
void t_p(P) {}
using CE = const enum { ce_a };
void t_ce(CE) {}
namespace { struct Anon {}; }
void t_box(Box<Anon>) {}
void call_internal() { t_cl(CL{1}); t_p(nullptr); t_ce(ce_a); t_box(Box<Anon>{}); }
";

const WP4237_USER_SRC: &str = "\
import m;
int main() {
  AS s{41};
  t7(s);
  call_t9();
  call_internal();
  return (s.g() == 42 && t8(AE::a) == 3) ? 0 : 1;
}
";

fn wp4237_check_clang_symbols(d: &Path, k_syms: &[String]) {
    for cc in ["clang++-22", "clang++-19"] {
        let has_cc = Command::new(cc)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok();
        if !has_cc {
            continue;
        }
        let pcm = format!("m_{cc}.pcm");
        let o1 = Command::new(cc)
            .args(["-std=c++20", "--precompile", "m.cppm", "-o", &pcm])
            .current_dir(d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(o1.status.success(), "{cc} precompile:\n{}", String::from_utf8_lossy(&o1.stderr));
        let o2 = Command::new(cc)
            .args(["-std=c++20", "-S", "-emit-llvm", &pcm, "-o", "-"])
            .current_dir(d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(o2.status.success(), "{cc} emit-llvm:\n{}", String::from_utf8_lossy(&o2.stderr));
        let clang_ir = String::from_utf8_lossy(&o2.stdout);
        let mut c_syms: Vec<String> = ir_defined_symbols(&clang_ir)
            .into_iter()
            .map(|(_, s)| s)
            .filter(|s| s != "_ZGIW1m")
            .collect();
        c_syms.sort();
        assert_eq!(k_syms, c_syms.as_slice(), "kiln vs {cc} defined symbols in m.cppm");
    }
}

/// WP-4237: alias-named unnamed classes and enumerations (`export using AS =
/// struct { ... };`, `export using AE = enum { ... };`, non-exported module
/// linkage `using MS = struct { ... };`) get their alias name for linkage
/// purposes (`[dcl.typedef]/9`), emit external/module-linkage symbols matching
/// clang 19 and 22 (`_ZW1m2t7S_2AS`, `_ZNW1m2AS1gEv`, `_ZW1m2t8S_2AE`,
/// `_ZW1m2t9S_2MS`), keep non-qualifying cv/pointer alias forms internal, and
/// round-trip across all three BMI modes (`kind=1`, `kind=2`, `kind=2 --bmi-image`).
#[test]
fn wp4237_alias_named_anon_tag_linkage_and_bmi() {
    let d = scratch("wp4237-mod-alias-anon");
    std::fs::write(d.join("m.cppm"), WP4237_IFACE_SRC).unwrap();
    std::fs::write(d.join("u.cpp"), WP4237_USER_SRC).unwrap();

    ok(&d, &["-S", "-emit-llvm", "m.cppm", "-o", "m.ll"]);
    let ir = std::fs::read_to_string(d.join("m.ll")).unwrap();
    let syms = ir_defined_symbols(&ir);

    for expected in [
        "_ZW1m2t7S_2AS",
        "_ZNW1m2AS1gEv",
        "_ZW1m2t8S_2AE",
        "_ZW1m2t9S_2MS",
        "_ZW1m7call_t9v",
        "_ZW1m13call_internalv",
    ] {
        assert!(
            syms.iter().any(|(p, s)| !p.starts_with("internal") && s == expected),
            "expected non-internal {expected} in m.cppm: {syms:?}"
        );
    }
    for expected in
        ["_Z4t_cl3$_0", "_Z3t_pP3$_1", "_Z4t_ce3$_2", "_Z5t_boxW1m3BoxIN12_GLOBAL__N_14AnonEE"]
    {
        assert!(
            syms.iter().any(|(p, s)| p.starts_with("internal") && s == expected),
            "expected internal {expected} in m.cppm: {syms:?}"
        );
    }

    let mut k_syms: Vec<String> =
        syms.into_iter().map(|(_, s)| s).filter(|s| s != "_ZGIW1m").collect();
    k_syms.sort();
    wp4237_check_clang_symbols(&d, &k_syms);

    for (tag, flags) in [
        ("k1", vec!["-fkiln-bmi-kind=1"]),
        ("k2", vec!["-fkiln-bmi-kind=2"]),
        ("img", vec!["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ] {
        let pcm = format!("m_{tag}.pcm");
        let m_obj = format!("m_{tag}.o");
        let u_obj = format!("u_{tag}.o");
        let exe = format!("prog_{tag}");
        let f_mod = format!("-fmodule-file=m={pcm}");

        let mut a1 = flags.clone();
        a1.extend(["--precompile", "m.cppm", "-o", &pcm]);
        ok(&d, &a1);

        let mut a2 = flags.clone();
        a2.extend(["-c", &pcm, "-o", &m_obj]);
        ok(&d, &a2);

        let mut a3 = flags.clone();
        a3.extend(["-c", &f_mod, "u.cpp", "-o", &u_obj]);
        ok(&d, &a3);

        ok(&d, &[&m_obj, &u_obj, "-o", &exe]);
        let run = Command::new(d.join(&exe)).status().unwrap();
        assert!(run.success(), "{tag} execution failed: {run}");
    }
}

/// Namespace-scope anonymous unions with default member initializers (on the
/// first member, on a later member, inside a named or unnamed namespace, and
/// in a nested anonymous struct) must round-trip through BMI declaration
/// images without diagnosing premature NSDMI use, and produce the initialized
/// runtime values across `--bmi-kind=1`, `--bmi-kind=2`, and `-fkiln-bmi-image`.
#[test]
fn namespace_anon_union_default_member_init_bmi_image() {
    let d = scratch("ns-anon-union-dmi-bmi");
    std::fs::write(
        d.join("m.cppm"),
        "export module m_anon_dmi;
static union { int iv_first = 5; };
static union { int skip_a; int iv_later = 5; };
namespace named {
  static union { int ns_first = 5; };
  static union { int skip_b; int ns_later = 5; };
}
namespace {
  union { int skip_c; int anon_ns_iv = 5; };
}
static union {
  int skip_outer;
  struct {
    int skip_inner;
    int nested_iv = 5;
  };
};
export int get_first() { return iv_first; }
export int get_later() { return iv_later; }
export int get_ns_first() { return named::ns_first; }
export int get_ns_later() { return named::ns_later; }
export int get_anon_ns() { return anon_ns_iv; }
export int get_nested() { return nested_iv; }
",
    )
    .unwrap();
    std::fs::write(
        d.join("main.cpp"),
        "import m_anon_dmi;
int main() {
  return (get_first() == 5 && get_later() == 5 && get_ns_first() == 5 && get_ns_later() == 5
          && get_anon_ns() == 5 && get_nested() == 5)
             ? 0
             : 1;
}
",
    )
    .unwrap();

    for (tag, flags, expect_img) in [
        ("k1", vec!["-fkiln-bmi-kind=1"], false),
        ("k2", vec!["-fkiln-bmi-kind=2"], false),
        ("img", vec!["-fkiln-bmi-kind=2", "-fkiln-bmi-image"], true),
    ] {
        let pcm = format!("m_{tag}.pcm");
        let mod_o = format!("m_{tag}.o");
        let main_o = format!("main_{tag}.o");
        let exe = format!("prog_{tag}");
        let mod_arg = format!("-fmodule-file=m_anon_dmi={pcm}");
        let mod_out = format!("-fmodule-output={pcm}");

        let mut mod_args = flags.clone();
        mod_args.extend(["-c", "m.cppm", &mod_out, "-o", &mod_o]);
        ok(&d, &mod_args);

        let mut main_args = flags.clone();
        if expect_img {
            main_args.push("-v");
        }
        main_args.extend(["-c", &mod_arg, "main.cpp", "-o", &main_o]);
        let out = kiln(&d, &main_args);
        assert_eq!(out.code, 0, "{tag} main.cpp failed:\n{}", out.stderr);
        if expect_img {
            assert!(
                out.stderr.contains("imported 'm_anon_dmi' from its declaration image"),
                "{tag}: expected declaration-image import, got:\n{}",
                out.stderr
            );
        }

        ok(&d, &[&mod_o, &main_o, "-o", &exe]);
        let run = Command::new(d.join(&exe)).output().unwrap();
        assert!(run.status.success(), "{tag}: runtime check failed: {:?}", run.status);
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn export_using_gmf_enum_enumerators_all_bmi_modes() {
    let d = scratch("export-using-gmf-enum");
    std::fs::write(
        d.join("h2.h"),
        r"#pragma once
enum En { ea = 4 };
inline constexpr int fe(En e) { return e; }

enum class Sc { sa = 7 };
inline constexpr int fsc(Sc s) { return static_cast<int>(s); }

typedef enum { ta = 11 } E;
inline constexpr int fte(E e) { return e; }

typedef enum { ta2 = 12 } EExp;
using U = enum { ua = 13 };

enum En2 { eb = 17 };
typedef En2 En2Td;
using En2Alias = En2;

namespace N {
enum NEn { na = 19 };
}

namespace M {
enum MEn { ma = 23 };
}

inline namespace I {
enum IEn { ia = 29 };
}

enum Fwd : int;
enum Fwd : int { fa = 31 };

inline constexpr int use_all(En e, Sc s, E t) {
  return fe(e) + fsc(s) + fte(t);
}
",
    )
    .unwrap();
    std::fs::write(
        d.join("m.cppm"),
        r#"module;
#include "h2.h"
export module m;
export using ::En;
export using ::fe;
export using ::Sc;
export using ::fsc;
export using ::E;
export using ::fte;
export using ::EExp;
export using ::ta2;
export using ::U;
export using ::En2Td;
export using ::En2Alias;
export namespace N {
  using N::NEn;
}
export using M::MEn;
export using ::IEn;
export using ::Fwd;
export using ::use_all;
export int module_fn(En e) { return fe(e) + 1; }
"#,
    )
    .unwrap();
    std::fs::write(
        d.join("b.cpp"),
        r"import m;

static_assert(En::ea == 4);
static_assert(ea == 4);
static_assert(::ea == 4);
static_assert(fe(En::ea) == 4);
static_assert(fe(ea) == 4);
static_assert(fsc(Sc::sa) == 7);
static_assert(E::ta == 11);
static_assert(fte(E::ta) == 11);
static_assert(EExp::ta2 == 12);
static_assert(ta2 == 12);
static_assert(U::ua == 13);
static_assert(En2Td::eb == 17);
static_assert(En2Alias::eb == 17);
static_assert(N::NEn::na == 19);
static_assert(N::na == 19);
static_assert(MEn::ma == 23);
static_assert(IEn::ia == 29);
static_assert(ia == 29);
static_assert(Fwd::fa == 31);
static_assert(fa == 31);
static_assert(use_all(En::ea, Sc::sa, E::ta) == 22);

int from_using_ns() {
  using namespace N;
  return na;
}

int main() {
  enum En x = ea;
  int sum = fe(En::ea) + fe(x) + fsc(Sc::sa) + fte(E::ta) + EExp::ta2 + ta2
            + U::ua + En2Td::eb + En2Alias::eb + N::NEn::na + N::na
            + from_using_ns() + MEn::ma + IEn::ia + ia + Fwd::fa + fa
            + module_fn(En::ea);
  // 4 + 4 + 7 + 11 + 12 + 12 + 13 + 17 + 17 + 19 + 19 + 19 + 23 + 29 + 29 + 31 + 31 + 5 = 302
  return sum == 302 ? 0 : 1;
}
",
    )
    .unwrap();

    // Negative cases matching clang 22: plain enumerators are NOT visible
    // when only a typedef/alias was exported, or when a namespace enum was
    // exported into a different namespace, or when an inline-namespace enum
    // was exported only at global scope.
    let neg_cases = [
        ("neg_typedef_anon.cpp", "import m;\nint f() { return ta; }\n"),
        ("neg_using_anon.cpp", "import m;\nint f() { return ua; }\n"),
        ("neg_alias_named.cpp", "import m;\nint f() { return eb; }\n"),
        ("neg_cross_ns_plain.cpp", "import m;\nint f() { return ma; }\n"),
        ("neg_cross_ns_qual.cpp", "import m;\nint f() { return M::ma; }\n"),
        ("neg_inline_ns_qual.cpp", "import m;\nint f() { return I::ia; }\n"),
    ];
    for (file, src) in neg_cases {
        std::fs::write(d.join(file), src).unwrap();
    }

    for (tag, flags) in [
        ("k1", vec!["-fkiln-bmi-kind=1"]),
        ("k2", vec!["-fkiln-bmi-kind=2", "-fno-kiln-bmi-image"]),
        ("img", vec!["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ] {
        let pcm = format!("m_{tag}.pcm");
        let m_obj = format!("m_{tag}.o");
        let b_obj = format!("b_{tag}.o");
        let exe = format!("prog_{tag}");
        let f_mod = format!("-fmodule-file=m={pcm}");

        let f_out = format!("-fmodule-output={pcm}");
        let mut mod_args = flags.clone();
        mod_args.extend(["-c", "m.cppm", &f_out, "-o", &m_obj]);
        ok(&d, &mod_args);

        let mut cli_args = flags.clone();
        cli_args.extend(["-c", &f_mod, "b.cpp", "-o", &b_obj]);
        ok(&d, &cli_args);

        ok(&d, &[&m_obj, &b_obj, "-o", &exe]);
        let run = Command::new(d.join(&exe)).output().unwrap();
        assert!(run.status.success(), "{tag} run failed with {:?}", run.status.code());

        for (file, _) in neg_cases {
            let mut neg_args = flags.clone();
            neg_args.extend(["-fsyntax-only", &f_mod, file]);
            let o = kiln(&d, &neg_args);
            assert_ne!(o.code, 0, "{tag} expected {file} to fail");
        }
    }
}

#[test]
fn export_using_purview_enum_enumerators_declaration_image() {
    let d = scratch("export-using-purview-enum-image");
    // Verify a pure-purview module carried directly by the declaration image
    // (`-fkiln-bmi-image`, 0 refused decls) with `export using` of enums
    // (named unscoped, scoped, typedef unnamed, alias).
    std::fs::write(
        d.join("m_img.cppm"),
        r"export module m_img;
export namespace N {
  enum NEn { na = 19 };
  enum class NSc { sa = 7 };
  typedef enum { ta = 11 } NE;
  using NEnAlias = NEn;
}
export using N::NEn;
export using N::NSc;
export using N::NE;
export using N::NEnAlias;
export inline constexpr int fimg(NEn e, NSc s, NE t) {
  return e + static_cast<int>(s) + t;
}
",
    )
    .unwrap();
    std::fs::write(
        d.join("b_img.cpp"),
        r"import m_img;
static_assert(NEn::na == 19);
static_assert(N::na == 19);
static_assert(static_cast<int>(NSc::sa) == 7);
static_assert(NE::ta == 11);
static_assert(NEnAlias::na == 19);
static_assert(fimg(NEn::na, NSc::sa, NE::ta) == 37);
int main() { return fimg(NEn::na, NSc::sa, NE::ta) == 37 ? 0 : 1; }
",
    )
    .unwrap();
    std::fs::write(d.join("b_img_neg.cpp"), "import m_img;\nint f() { return na; }\n").unwrap();
    let img_mod = kiln(
        &d,
        &[
            "-fkiln-bmi-kind=2",
            "-fkiln-bmi-image",
            "-fkiln-bmi-image-census",
            "-c",
            "m_img.cppm",
            "-fmodule-output=m_img.pcm",
            "-o",
            "m_img.o",
        ],
    );
    assert_eq!(img_mod.code, 0, "m_img.cppm:\n{}", img_mod.stderr);
    assert!(
        img_mod.stderr.contains(", 0 not"),
        "expected declaration image to carry all decls of m_img.cppm:\n{}",
        img_mod.stderr
    );
    ok(
        &d,
        &[
            "-fkiln-bmi-kind=2",
            "-fkiln-bmi-image",
            "-c",
            "-fmodule-file=m_img=m_img.pcm",
            "b_img.cpp",
            "-o",
            "b_img.o",
        ],
    );
    ok(&d, &["m_img.o", "b_img.o", "-o", "prog_img_carried"]);
    let run = Command::new(d.join("prog_img_carried")).output().unwrap();
    assert!(run.status.success(), "prog_img_carried failed");
    let neg = kiln(
        &d,
        &[
            "-fkiln-bmi-kind=2",
            "-fkiln-bmi-image",
            "-fsyntax-only",
            "-fmodule-file=m_img=m_img.pcm",
            "b_img_neg.cpp",
        ],
    );
    assert_ne!(neg.code, 0, "expected plain `na` from N::NEn re-exported to :: to fail");
}

/// WP-4311: `[basic.start.dynamic]/3` importer-first dynamic initialization
/// guarantees for imported inline variables across all three BMI modes
/// (`--bmi-kind=1`, `--bmi-kind=2`, and `--bmi-kind=2 -fkiln-bmi-image`) and
/// both link orders (module-first and importer-first).
///
/// Kiln intentionally preserves base eager comdat-keyed guarded initialization
/// for imported non-internal inline variables ahead of the importer's ordered
/// variables (WP-1653) rather than adopting clang's importer-first violation:
/// 1. `int w = get_cfg();` where non-inline module function `get_cfg()` (and an
///    in-class member of a module class, which is non-inline in a named module)
///    reads `export inline Cfg cfg` gives `w == 42` even when linked
///    importer-first (including under `--bmi-image`).
/// 2. `b2`'s initializer reads `a2` while `main` references only `b2`: `a2` is
///    initialized before `b2` without segfaulting in either link order.
/// 3. Imported inline `einl` always initializes before the importer's ordered
///    `main_o` (never `+main_o +einl`).
/// 4. An imported function template referencing inline `ti` and variable
///    template `vt<int>` runs `+ti` before `+vt`, and imported inline variables
///    named only in a discarded `if constexpr` branch or `sizeof`/`decltype`
///    are initialized ahead of `main_o`.
#[test]
#[allow(clippy::too_many_lines, reason = "tests both link orders across all three BMI modes")]
fn wp4311_importer_first_standard_init_order() {
    let d = scratch("wp4311-std-init-order");
    std::fs::write(
        d.join("m.cppm"),
        r#"export module wp4311_std;
extern "C" int printf(const char*, ...);

export struct Log {
  const char* name;
  Log(const char* n) : name(n) { printf("+%s ", name); }
  ~Log() { printf("-%s ", name); }
};

export struct Cfg {
  int val;
  Cfg() : val(42) {}
};
export inline Cfg cfg;
export int get_cfg() { return cfg.val; }

export struct CfgBox {
  // In a named module, an in-class member definition is NOT implicitly inline.
  int read_cfg() { return cfg.val; }
};

export struct Holder {
  int storage;
  int* ptr;
  Holder() : storage(77), ptr(&storage) {}
};
export struct Reader {
  int val;
  Reader(Holder& h) : val(*h.ptr) {}
};
export inline Holder a2;
export inline Reader b2(a2);

export inline Log einl("einl");
export inline Log ti("ti");
export inline Log disc("disc");
export inline Log uneval("uneval");
export template <class T> Log vt("vt");

export template <class T>
int use_tpl() {
  (void)ti.name;
  (void)vt<T>.name;
  if constexpr (false) {
    (void)disc.name;
  }
  return (int)sizeof(uneval) + (int)sizeof(decltype(uneval));
}
"#,
    )
    .unwrap();
    std::fs::write(
        d.join("main.cpp"),
        r#"import wp4311_std;
extern "C" int printf(const char*, ...);

int w = get_cfg();
CfgBox box_inst;
int w_mem = box_inst.read_cfg();
Log main_o("main_o");

int main() {
  int r = b2.val;
  int sz = use_tpl<int>();
  printf("w=%d wm=%d r=%d sz=%d\n", w, w_mem, r, sz > 0 ? 1 : 0);
  return (w == 42 && w_mem == 42 && r == 77 && sz > 0) ? 0 : 1;
}
"#,
    )
    .unwrap();

    for (tag, flags) in [
        ("k1", vec!["-fkiln-bmi-kind=1"]),
        ("k2", vec!["-fkiln-bmi-kind=2"]),
        ("img", vec!["-fkiln-bmi-kind=2", "-fkiln-bmi-image"]),
    ] {
        let pcm = format!("m_{tag}.pcm");
        let m_obj = format!("m_{tag}.o");
        let u_obj = format!("u_{tag}.o");
        let f_mod = format!("-fmodule-file=wp4311_std={pcm}");

        let mut a1 = flags.clone();
        a1.extend(["--precompile", "m.cppm", "-o", &pcm]);
        ok(&d, &a1);

        let mut a2 = flags.clone();
        a2.extend(["-c", &pcm, "-o", &m_obj]);
        ok(&d, &a2);

        let mut a3 = flags.clone();
        a3.extend(["-c", &f_mod, "main.cpp", "-o", &u_obj]);
        ok(&d, &a3);

        for (order_tag, objs) in [("mod_first", [&m_obj, &u_obj]), ("imp_first", [&u_obj, &m_obj])]
        {
            let exe = format!("prog_{tag}_{order_tag}");
            ok(&d, &[objs[0], objs[1], "-o", &exe]);
            let out = Command::new(d.join(&exe)).output().unwrap();
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success(),
                "{tag}/{order_tag} failed ({:?}): stdout={stdout:?}",
                out.status
            );
            assert!(
                stdout.contains("w=42 wm=42 r=77 sz=1\n"),
                "{tag}/{order_tag} wrong runtime values: {stdout:?}"
            );
            let pos = |tok: &str| {
                stdout
                    .find(tok)
                    .unwrap_or_else(|| panic!("{tag}/{order_tag} missing {tok} in {stdout:?}"))
            };
            // [basic.start.dynamic]/3: imported inline variables initialize
            // ahead of the importer's ordered variables in both link orders.
            assert!(
                pos("+einl ") < pos("+main_o "),
                "{tag}/{order_tag}: einl must precede main_o: {stdout:?}"
            );
            // Pin current behaviour: `vt<int>` is an implicit instantiation
            // (unordered by [basic.start.dynamic]/3), and kiln initializes
            // imported inline `ti` before `vt<int>` across all modes/orders.
            assert!(
                pos("+ti ") < pos("+vt "),
                "{tag}/{order_tag}: pinned order ti before vt: {stdout:?}"
            );
            assert!(
                pos("+disc ") < pos("+main_o ") && pos("+uneval ") < pos("+main_o "),
                "{tag}/{order_tag}: disc/uneval must precede main_o: {stdout:?}"
            );
        }
    }
}

#[test]
fn dependent_scope_marker_qualifiers_declaration_image() {
    const M_TTP: &str = r"export module m_ttp;
export {
struct S1 { struct X { template <class U> struct Z { using type = U; }; }; };
template <class T, class Q> struct PTtp { static constexpr int v = 0; };
template <class T, template <typename T::X::template Z<int>::type> class TT>
struct PTtp<T, TT<0>> { static constexpr int v = 1; };
template <int N> struct Box {};
}
";
    const M_CUR: &str = r"export module m_cur;
export {
struct Base { template <class U> struct M { static constexpr int v = 17; }; };
template <class T> struct C : T {
  static constexpr int get() { return C::template M<T>::v; }
};
}
";
    const M_DECLTYPE: &str = r"export module m_decltype;
export {
struct Wrap { using type = int; static constexpr int val = 42; };
template <class T> struct UseDecltype {
  using type = typename decltype(T{})::type;
  static constexpr type get() { return decltype(T{})::val; }
};
}
";
    const USE_ALL: &str = r"import m_ttp;
import m_cur;
import m_decltype;
static_assert(PTtp<S1, Box<0>>::v == 1);
static_assert(PTtp<S1, int>::v == 0);
static_assert(C<Base>::get() == 17);
static_assert(UseDecltype<Wrap>::get() == 42);
int main() {
  UseDecltype<Wrap>::type x = UseDecltype<Wrap>::get();
  return (PTtp<S1, Box<0>>::v == 1 && C<Base>::get() == 17 && x == 42) ? 0 : 1;
}
";

    let d = scratch("dependent-scope-marker-image");
    // 1. Dependent template-id qualifier in partial-spec TTP (`T::X::template Z<int>::type`).
    // 2. Dependent template-id on current instantiation with dependent base (`C::template M<T>::v`).
    // 3. Dependent `decltype(e)::name` qualifier.
    // All three must emit a declaration image (never falling back on Sema's transient
    // unlinked `decltype_scope_marker` alias) and import/instantiate cleanly from the image.
    let mods = [
        ("m_ttp", "m_ttp.cppm", "m_ttp.pcm", M_TTP),
        ("m_cur", "m_cur.cppm", "m_cur.pcm", M_CUR),
        ("m_decltype", "m_decltype.cppm", "m_decltype.pcm", M_DECLTYPE),
    ];
    for &(name, src, pcm, body) in &mods {
        std::fs::write(d.join(src), body).unwrap();
        let pre = kiln(
            &d,
            &[
                "-std=c++20",
                "-v",
                "-fkiln-bmi-image",
                "--precompile",
                "-x",
                "c++-module",
                src,
                "-o",
                pcm,
            ],
        );
        assert_eq!(pre.code, 0, "{name} precompile failed:\n{}", pre.stderr);
        assert!(
            pre.stderr.contains("with a declaration image"),
            "{name} did not emit a declaration image:\n{}",
            pre.stderr
        );
    }
    std::fs::write(d.join("use_all.cpp"), USE_ALL).unwrap();
    let imp = kiln(
        &d,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-bmi-image",
            "-fmodule-file=m_ttp=m_ttp.pcm",
            "-fmodule-file=m_cur=m_cur.pcm",
            "-fmodule-file=m_decltype=m_decltype.pcm",
            "-c",
            "use_all.cpp",
            "-o",
            "use_all.o",
        ],
    );
    assert_eq!(imp.code, 0, "importer compile failed:\n{}", imp.stderr);
    for &(name, ..) in &mods {
        assert!(
            imp.stderr.contains(&format!("imported '{name}' from its declaration image")),
            "expected '{name}' to import from its declaration image:\n{}",
            imp.stderr
        );
    }
    ok(&d, &["use_all.o", "-o", "use_all"]);
    let run = Command::new(d.join("use_all")).output().unwrap();
    assert!(run.status.success(), "use_all failed: {:?}", run.status.code());
}

/// WP-4668: native BMI declaration images carry both `COLD_DTOR_WRITTEN`
/// (`ExprArena::dtor_written_type`) and the companion `RefRole::Type`
/// written-reference entries for explicit destructor calls.
#[test]
#[allow(clippy::too_many_lines, reason = "end-to-end BMI image precompile + import + AST test")]
fn destructor_written_types_round_trip_through_bmi_image() {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;
    use kiln_ast::types::TypeView;
    use kiln_ast::written_refs::RefRole;
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};

    const MOD: &str = "\
export module dtor_mod;
export struct Impl { ~Impl() {} };
export template <typename T>
struct Expected {
  using error_type = Impl;
  Impl *get();
  ~Expected() { get()->~error_type(); }
};
export namespace detail {
struct Box { ~Box() {} };
using BoxAlias = Box;
}
export namespace legacy::detail {
struct Item { ~Item() {} };
}
export namespace legacy {
struct Wrapper {
  detail::Item member;
  void destroy() { member.detail::Item::~Item(); }
};
}
export namespace fwd_ns {
class Buf;
template <class T> T as();
class Buf { public: ~Buf() {} };
inline void destroy_unqual() { as<Buf>().~Buf(); }
}
export namespace scalar_ns { using ScalarAlias = int; }
export inline void destroy_alias(detail::Box *bp, int *ip) {
  using namespace detail;
  bp->~BoxAlias();
  ip->scalar_ns::ScalarAlias::~ScalarAlias();
}
";
    const IMP: &str = "\
import dtor_mod;
void force(Expected<int> *e, detail::Box *b, int *ip) {
  e->~Expected();
  destroy_alias(b, ip);
  fwd_ns::destroy_unqual();
  legacy::Wrapper w;
  w.destroy();
}
";
    let d = scratch("dtor-written-types-bmi");
    let mod_path = d.join("dtor_mod.cppm");
    let pcm_path = d.join("dtor_mod.pcm");
    let imp_path = d.join("imp.cpp");
    std::fs::write(&mod_path, MOD).unwrap();
    std::fs::write(&imp_path, IMP).unwrap();

    let pre = kiln(
        &d,
        &[
            "-std=c++20",
            "-v",
            "-fkiln-written-refs",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "dtor_mod.cppm",
            "-o",
            "dtor_mod.pcm",
        ],
    );
    assert_eq!(pre.code, 0, "precompile failed:\n{}", pre.stderr);
    assert!(
        pre.stderr.contains("with a declaration image"),
        "expected declaration image:\n{}",
        pre.stderr
    );

    let check_imp = kiln(
        &d,
        &[
            "-std=c++20",
            "-v",
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-bmi-image",
            "-fmodule-file=dtor_mod=dtor_mod.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(check_imp.code, 0, "importer failed:\n{}", check_imp.stderr);
    assert!(
        check_imp.stderr.contains("imported 'dtor_mod' from its declaration image"),
        "expected import from declaration image:\n{}",
        check_imp.stderr
    );

    let args = vec![
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        "-fkiln-written-refs".to_owned(),
        "-fkiln-bmi-image".to_owned(),
        format!("-fmodule-file=dtor_mod={}", pcm_path.to_str().unwrap()),
        imp_path.to_str().unwrap().to_owned(),
    ];
    let rep = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        let ast = fe.ast;
        let error_sym = ast.symbols().intern("error_type");
        let mut typedef_decls = Vec::new();
        for i in 1..=ast.exprs.len() {
            let e = kiln_ast::ExprId::new(i as u32);
            if ast.exprs.get(e).kind() == ExprKind::MemberExpr
                && ast.decls.get(ast.exprs.decl(e)).kind() == DeclKind::CXXDestructor
                && let Some(qt) = ast.exprs.dtor_written_type(e)
                && let TypeView::Typedef { decl, .. } = ast.types.view(qt.ty())
                && ast.decls.get(decl).name().as_ident() == Some(error_sym)
            {
                typedef_decls.push(decl);
            }
        }
        assert_eq!(
            typedef_decls.len(),
            2,
            "expected imported pattern + Expected<int> instantiation dtor_written_type"
        );
        assert_ne!(typedef_decls[0], typedef_decls[1]);

        let refs = &ast.written_refs;
        let has_linked = |name: &str| {
            let sym = ast.symbols().intern(name);
            refs.iter().any(|(id, r)| {
                r.role == RefRole::Type
                    && refs.tilde(id).is_some()
                    && r.entity.is_some_and(|e| ast.decls.get(e).name().as_ident() == Some(sym))
                    && refs.dtor_primary(id).is_some_and(|p| {
                        refs.get(p).role == RefRole::Member && refs.dtor_companion(p) == Some(id)
                    })
            })
        };
        assert!(has_linked("error_type"), "missing linked companion ~error_type after BMI import");
        assert!(has_linked("Item"), "missing linked companion qualified ~Item after BMI import");
        assert!(has_linked("Buf"), "missing linked companion unqualified ~Buf after BMI import");
        let box_alias_sym = ast.symbols().intern("BoxAlias");
        let has_box_alias_route = refs.iter().any(|(id, r)| {
            r.role == RefRole::Type
                && refs.tilde(id).is_some()
                && r.entity
                    .is_some_and(|e| ast.decls.get(e).name().as_ident() == Some(box_alias_sym))
                && refs.using_directive(id).is_some()
                && refs.dtor_primary(id).is_some_and(|p| refs.dtor_companion(p) == Some(id))
        });
        assert!(has_box_alias_route, "missing linked BoxAlias udir route after BMI import");
        let scalar_sym = ast.symbols().intern("ScalarAlias");
        let scalar_tilde = refs
            .iter()
            .find(|&(id, r)| {
                r.role == RefRole::Type
                    && refs.tilde(id).is_some()
                    && r.entity
                        .is_some_and(|e| ast.decls.get(e).name().as_ident() == Some(scalar_sym))
            })
            .map(|(id, _)| id)
            .expect("missing scalar pseudo-dtor after BMI import");
        assert_eq!(refs.dtor_primary(scalar_tilde), None);
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "{:?}", rep.first_error);
}

/// WP-4670: a module interface unit whose valid SFINAE-failed function template
/// deduction leaves an `INVALID` specialization in its declaration list still
/// emits a BMI declaration image and imports cleanly with written-reference
/// flags and substitution keys OFF.
#[test]
fn invalid_sfinae_specialization_imports_from_bmi_image_keys_off() {
    const MOD: &str = "\
export module m;
export {
template<class T> typename T::missing fail_fn(T);
inline long fail_fn(...) { return 7; }
struct Empty {};
inline long trigger() { return fail_fn(Empty{}); }
}
";
    const IMP: &str = "\
import m;
long use() { return trigger() + fail_fn(Empty{}); }
";
    let d = scratch("invalid-sfinae-spec-bmi-keys-off");
    std::fs::write(d.join("m.cppm"), MOD).unwrap();
    std::fs::write(d.join("imp.cpp"), IMP).unwrap();

    let pre = kiln(
        &d,
        &["-v", "-fkiln-bmi-image", "--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"],
    );
    assert_eq!(pre.code, 0, "precompile failed:\n{}", pre.stderr);
    assert!(
        pre.stderr.contains("with a declaration image"),
        "expected declaration image:\n{}",
        pre.stderr
    );

    let imp =
        kiln(&d, &["-v", "-fsyntax-only", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "imp.cpp"]);
    assert_eq!(imp.code, 0, "importer failed:\n{}", imp.stderr);
    assert!(
        imp.stderr.contains("imported 'm' from its declaration image"),
        "expected import from declaration image:\n{}",
        imp.stderr
    );
}

const WP4822_MOD: &str = "\
export module m;
export namespace A { template<class T> constexpr int f(T) { return 1; } }
export namespace B { template<class T, class U> constexpr int f(T, U) { return 2; } }
using namespace A;
using namespace B;
export template<class P> int use() { P p = &f<int>; return p ? 1 : 0; }
export template<class P, class... Args> constexpr int call_sel(Args... args) {
    P p = &f<int>;
    return p(args...);
}
export template<class P> constexpr P var_fp = &f<int>;
export template<class P, class... Args> constexpr int call_cast(Args... args) {
    auto p = static_cast<P>(&f<int>);
    return p(args...);
}
template<class U>
constexpr int invoke_2(int (*fn)(int, U), int a, U b) {
    return fn(a, b);
}
export template<class U> constexpr int deduce_call(U u) {
    return invoke_2(&f<int>, 1, u);
}

namespace hidden_a { template<class T> constexpr int g(T) { return 10; } }
namespace hidden_b { template<class T, class U> constexpr int g(T, U) { return 20; } }
using hidden_a::g;
using hidden_b::g;
export template<class P, class... Args> constexpr int call_shadow(Args... args) {
    P p = &g<int>;
    return p(args...);
}

export struct S {
    template<class T> static constexpr int sf(T) { return 100; }
    template<class T, class U> static constexpr int sf(T, U) { return 200; }
    template<class T> constexpr int mf(T) const { return 300; }
    template<class T, class U> constexpr int mf(T, U) const { return 400; }
};
export template<class P, class... Args> constexpr int call_static_mem(Args... args) {
    P p = &S::sf<int>;
    return p(args...);
}
export template<class P, class... Args> constexpr int call_mem(Args... args) {
    P p = &S::mf<int>;
    S s{};
    return (s.*p)(args...);
}
";

const WP4822_IMP: &str = "\
import m;
int b = use<int(*)(int, long)>();
int a = use<int(*)(int)>();
static_assert(call_sel<int(*)(int, long)>(1, 2L) == 2);
static_assert(call_sel<int(*)(int)>(1) == 1);
static_assert(var_fp<int(*)(int, long)>(1, 2L) == 2);
static_assert(var_fp<int(*)(int)>(1) == 1);
static_assert(call_cast<int(*)(int, long)>(1, 2L) == 2);
static_assert(call_cast<int(*)(int)>(1) == 1);
static_assert(deduce_call(2L) == 2);
static_assert(call_shadow<int(*)(int, long)>(1, 2L) == 20);
static_assert(call_shadow<int(*)(int)>(1) == 10);
static_assert(call_static_mem<int(*)(int, long)>(1, 2L) == 200);
static_assert(call_static_mem<int(*)(int)>(1) == 100);
static_assert(call_mem<int (S::*)(int, long) const>(1, 2L) == 400);
static_assert(call_mem<int (S::*)(int) const>(1) == 300);
";

/// WP-4822: BMI declaration image preserves the `[over.over]` overload set
/// (`ovl.template_id_refs`) of an early-resolved function template-id inside an
/// exported template so importers can retarget it to another overload (free
/// templates via using-directives, using-declarations / non-exported helpers,
/// static & non-static member function templates, variable templates, casts,
/// and call deduction).
#[test]
fn exported_template_over_over_template_id_bmi_image() {
    let d = scratch("wp4822-over-over-template-id-bmi");
    std::fs::write(d.join("m.cppm"), WP4822_MOD).unwrap();
    std::fs::write(d.join("imp.cpp"), WP4822_IMP).unwrap();

    let pre = kiln(
        &d,
        &["-v", "-fkiln-bmi-image", "--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"],
    );
    assert_eq!(pre.code, 0, "precompile failed:\n{}", pre.stderr);
    assert!(
        pre.stderr.contains("with a declaration image"),
        "expected declaration image:\n{}",
        pre.stderr
    );

    let imp =
        kiln(&d, &["-v", "-fsyntax-only", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "imp.cpp"]);
    assert_eq!(imp.code, 0, "BMI image importer failed:\n{}", imp.stderr);
    assert!(
        imp.stderr.contains("imported 'm' from its declaration image"),
        "expected import from declaration image:\n{}",
        imp.stderr
    );

    // Replay control must also accept identically.
    let replay =
        kiln(&d, &["-fsyntax-only", "-fno-kiln-bmi-image", "-fmodule-file=m=m.pcm", "imp.cpp"]);
    assert_eq!(replay.code, 0, "replay importer failed:\n{}", replay.stderr);

    // Written-references mode with invariant verification must also pass.
    let run_wr = |args: &[&str]| {
        let out = Command::new(kilnpp())
            .arg("-std=c++20")
            .args(args)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "kiln++ {args:?} failed:\n{err}");
        err
    };
    let pre_wr_err = run_wr(&[
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-written-refs",
        "--precompile",
        "-x",
        "c++-module",
        "m.cppm",
        "-o",
        "m_wr.pcm",
    ]);
    assert!(pre_wr_err.contains("with a declaration image"), "expected image:\n{pre_wr_err}");
    let imp_wr_err = run_wr(&[
        "-v",
        "-fsyntax-only",
        "-fkiln-bmi-image",
        "-fkiln-written-refs",
        "-fmodule-file=m=m_wr.pcm",
        "imp.cpp",
    ]);
    assert!(
        imp_wr_err.contains("imported 'm' from its declaration image"),
        "expected import from image:\n{imp_wr_err}"
    );
}

/// WP-4822: transitive module re-export (`export import base;`) preserves
/// `[over.over]` template-id overload sets when `base` is imported via its BMI
/// declaration image through `mid`.
#[test]
fn exported_template_over_over_template_id_transitive_bmi() {
    const BASE: &str = "\
export module base;
export namespace A { template<class T> constexpr int f(T) { return 1; } }
export namespace B { template<class T, class U> constexpr int f(T, U) { return 2; } }
using namespace A;
using namespace B;
export template<class P, class... Args> constexpr int use_base(Args... args) {
    P p = &f<int>;
    return p(args...);
}
";
    const MID: &str = "\
export module mid;
export import base;
";
    const IMP: &str = "\
import mid;
static_assert(use_base<int(*)(int, long)>(1, 2L) == 2);
static_assert(use_base<int(*)(int)>(1) == 1);
";
    let d = scratch("wp4822-over-over-template-id-transitive");
    std::fs::write(d.join("base.cppm"), BASE).unwrap();
    std::fs::write(d.join("mid.cppm"), MID).unwrap();
    std::fs::write(d.join("imp.cpp"), IMP).unwrap();

    let pre_base = kiln(
        &d,
        &[
            "-v",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "base.cppm",
            "-o",
            "base.pcm",
        ],
    );
    assert_eq!(pre_base.code, 0, "base precompile failed:\n{}", pre_base.stderr);
    assert!(
        pre_base.stderr.contains("with a declaration image"),
        "expected base declaration image:\n{}",
        pre_base.stderr
    );

    let pre_mid = kiln(
        &d,
        &[
            "-v",
            "-fkiln-bmi-image",
            "-fmodule-file=base=base.pcm",
            "--precompile",
            "-x",
            "c++-module",
            "mid.cppm",
            "-o",
            "mid.pcm",
        ],
    );
    assert_eq!(pre_mid.code, 0, "mid precompile failed:\n{}", pre_mid.stderr);
    assert!(
        pre_mid.stderr.contains("with a declaration image"),
        "expected mid declaration image:\n{}",
        pre_mid.stderr
    );

    let imp = kiln(
        &d,
        &[
            "-v",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fmodule-file=base=base.pcm",
            "-fmodule-file=mid=mid.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(imp.code, 0, "transitive importer failed:\n{}", imp.stderr);
    assert!(
        imp.stderr.contains("imported 'base' from its declaration image")
            && imp.stderr.contains("imported 'mid' from its declaration image"),
        "expected import of base and mid from declaration images:\n{}",
        imp.stderr
    );
}

/// WP-4856 (`[namespace.udecl]/1`, `[temp.variadic]/5`): a pack-expanded
/// `using typename Ts::In...;` inside an exported class template survives a
/// C++20 module BMI declaration image round-trip, instantiating for pack sizes
/// 0, 1, and 2 (same alias / diamond base) and diagnosing empty-pack use in
/// the importer.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "end-to-end BMI declaration image round-trip, empty-pack error, and written-refs test"
)]
fn exported_pack_using_typename_bmi_image() {
    const MOD: &str = "\
export module pack_using_typename;
export struct Base {
  struct In {
    static constexpr int k = 7;
    template <class U> struct Rebind { static constexpr int m = sizeof(U) + k; };
  };
};
export struct Shared {
  static constexpr int k = 42;
  template <class U> struct Rebind { static constexpr int m = sizeof(U) + k; };
};
export struct A1 { using In = Shared; int f(int x) { return x + 1; } };
export struct A2 { using In = Shared; int f(double x) { return int(x) + 2; } };
export template <class... Ts> struct Box : Ts... {
  using typename Ts::In...;
  static constexpr int w = In::k;
  In x{};
  In id(In a) { return a; }
  using Alias = In;
  template <class U, int N = In::k> struct M { static constexpr int v = N; };
  template <class U, int N = In::template Rebind<U>::m> struct M2 {
    static constexpr int v = N;
  };
};
export template <class... Ts> struct EmptyOk : Ts... {
  using typename Ts::In...;
  int a = 1;
  int use_in() { return In::k; }
};
export template <class... Ts> struct Mixed : Ts... {
  using typename Ts::In...;
  using Ts::f...;
  static constexpr int w = In::k;
};
";
    const IMP: &str = "\
import pack_using_typename;
static_assert(Box<Base>::w == 7);
static_assert(Box<Base>::M<int>::v == 7);
static_assert(Box<Base>::M2<int>::v == 7 + sizeof(int));
static_assert(Box<A1, A2>::w == 42);
static_assert(Mixed<A1, A2>::w == 42);
int use() {
  Box<Base> b;
  Base::In y = b.id(b.x);
  (void)y;
  EmptyOk<> e;
  Mixed<A1, A2> m;
  return e.a + m.f(1) + m.f(1.0);
}
";
    const IMP_EMPTY_ERR: &str = "\
import pack_using_typename;
int bad() { EmptyOk<> e; return e.use_in(); }
";
    const MOD_WR: &str = "\
export module pack_using_typename_wr;
export struct Base { struct In { static constexpr int k = 7; }; };
export template <class... Ts> struct Box : Ts... {
  using typename Ts::In...;
  In x;
  In id(In a) { return a; }
  static constexpr int get() { return In::k; }
  using Alias = In;
};
";
    const IMP_WR: &str = "\
import pack_using_typename_wr;
static_assert(Box<Base>::get() == 7);
int use() {
  Box<Base> b{};
  Box<Base>::Alias y = b.id(b.x);
  (void)y;
  return Box<Base>::get();
}
";

    let d = scratch("wp4856-pack-using-typename-bmi");
    std::fs::write(d.join("m.cppm"), MOD).unwrap();
    std::fs::write(d.join("imp.cpp"), IMP).unwrap();
    std::fs::write(d.join("imp_err.cpp"), IMP_EMPTY_ERR).unwrap();
    std::fs::write(d.join("m_wr.cppm"), MOD_WR).unwrap();
    std::fs::write(d.join("imp_wr.cpp"), IMP_WR).unwrap();

    let pre = kiln(
        &d,
        &["-v", "-fkiln-bmi-image", "--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"],
    );
    assert_eq!(pre.code, 0, "module precompile failed:\n{}", pre.stderr);
    assert!(
        pre.stderr.contains("with a declaration image"),
        "expected declaration image:\n{}",
        pre.stderr
    );

    let imp = kiln(
        &d,
        &[
            "-v",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fmodule-file=pack_using_typename=m.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(imp.code, 0, "importer failed:\n{}", imp.stderr);
    assert!(
        imp.stderr.contains("imported 'pack_using_typename' from its declaration image"),
        "expected import from declaration image:\n{}",
        imp.stderr
    );

    let imp_err = kiln(
        &d,
        &[
            "-v",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fmodule-file=pack_using_typename=m.pcm",
            "imp_err.cpp",
        ],
    );
    assert_eq!(imp_err.code, 1, "expected empty-pack error:\n{}", imp_err.stderr);
    assert!(
        imp_err.stderr.contains("imported 'pack_using_typename' from its declaration image"),
        "expected import from declaration image:\n{}",
        imp_err.stderr
    );
    assert!(
        imp_err
            .stderr
            .contains("error: member using declaration 'In' instantiates to an empty pack"),
        "unexpected importer error:\n{}",
        imp_err.stderr
    );

    let pre_wr = kiln(
        &d,
        &[
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            "m_wr.cppm",
            "-o",
            "m_wr.pcm",
        ],
    );
    assert_eq!(pre_wr.code, 0, "written-refs module precompile failed:\n{}", pre_wr.stderr);
    assert!(
        pre_wr.stderr.contains("with a declaration image"),
        "expected written-refs declaration image:\n{}",
        pre_wr.stderr
    );
    let imp_wr = kiln(
        &d,
        &[
            "-v",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fmodule-file=pack_using_typename_wr=m_wr.pcm",
            "imp_wr.cpp",
        ],
    );
    assert_eq!(imp_wr.code, 0, "written-refs importer failed:\n{}", imp_wr.stderr);
    assert!(
        imp_wr.stderr.contains("imported 'pack_using_typename_wr' from its declaration image"),
        "expected written-refs import from declaration image:\n{}",
        imp_wr.stderr
    );
}

/// WP-4885 (`[temp.dep.type]/1-2`, `[temp.res.general]`, `[namespace.udecl]/1`,
/// `[temp.variadic]/5`): out-of-line member definitions of exported class
/// templates whose return type, parameter type, static data member type, or
/// nested qualifier writes `typename Box<T>::In` / `typename PBox<Ts...>::In`
/// for an `UnresolvedUsingTypename` member survive a C++20 module BMI
/// declaration image round-trip and instantiate cleanly in an importer.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "end-to-end BMI declaration image round-trip, empty-pack error, and written-refs test"
)]
fn exported_out_of_line_using_typename_bmi_image() {
    const MOD: &str = "\
export module out_of_line_using_typename;
export struct Base {
  struct In {
    static constexpr int k = 7;
    struct Sub { int d = 13; };
    template <class U> struct Rebind { using type = U; int m = 42; };
    int v = 7;
  };
};
export struct Shared {
  struct Sub { int d = 13; };
  int v = 42;
};
export struct A1 { using In = Shared; };
export struct A2 { using In = Shared; };
export template <class T> struct Box : T {
  using typename T::In;
  In g(In);
  const In& ref(const In&);
  static In s;
  typename In::Sub sub(typename In::Sub);
  template <class U> typename In::template Rebind<U> rb(U);
};
template <class T> typename Box<T>::In Box<T>::g(typename Box<T>::In a) { return a; }
template <class T>
const typename Box<T>::In& Box<T>::ref(const typename Box<T>::In& a) { return a; }
template <class T> typename Box<T>::In Box<T>::s{};
template <class T>
typename Box<T>::In::Sub Box<T>::sub(typename Box<T>::In::Sub a) { return a; }
template <class T>
template <class U>
typename Box<T>::In::template Rebind<U> Box<T>::rb(U) { return {}; }
export template <class... Ts> struct PBox : Ts... {
  using typename Ts::In...;
  In g(In);
  static In s;
  typename In::Sub sub(typename In::Sub);
};
template <class... Ts>
typename PBox<Ts...>::In PBox<Ts...>::g(typename PBox<Ts...>::In a) { return a; }
template <class... Ts> typename PBox<Ts...>::In PBox<Ts...>::s{};
template <class... Ts>
typename PBox<Ts...>::In::Sub PBox<Ts...>::sub(typename PBox<Ts...>::In::Sub a) { return a; }
export template <class... Ts> struct EmptyBox : Ts... {
  using typename Ts::In...;
  In g(In);
};
template <class... Ts>
typename EmptyBox<Ts...>::In EmptyBox<Ts...>::g(In a) { return a; }
";
    const IMP: &str = "\
import out_of_line_using_typename;
int use() {
  Box<Base> b;
  auto x = b.g(Box<Base>::s);
  auto& r = b.ref(x);
  auto sub = b.sub({});
  auto rb = b.rb(1);
  PBox<Base> p1;
  PBox<A1, A2> p2;
  auto px = p1.g(PBox<Base>::s);
  auto py = p2.g(PBox<A1, A2>::s);
  auto psub = p2.sub({});
  return r.v + sub.d + rb.m + px.v + py.v + psub.d;
}
";
    const IMP_ERR: &str = "\
import out_of_line_using_typename;
EmptyBox<> bad;
";

    let d = scratch("wp4885-out-of-line-using-typename-bmi");
    std::fs::write(d.join("m.cppm"), MOD).unwrap();
    std::fs::write(d.join("imp.cpp"), IMP).unwrap();
    std::fs::write(d.join("imp_err.cpp"), IMP_ERR).unwrap();

    let pre = kiln(
        &d,
        &["-v", "-fkiln-bmi-image", "--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"],
    );
    assert_eq!(pre.code, 0, "module precompile failed:\n{}", pre.stderr);
    assert!(
        pre.stderr.contains("with a declaration image"),
        "expected declaration image:\n{}",
        pre.stderr
    );

    let imp = kiln(
        &d,
        &[
            "-v",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fmodule-file=out_of_line_using_typename=m.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(imp.code, 0, "importer failed:\n{}", imp.stderr);
    assert!(
        imp.stderr.contains("imported 'out_of_line_using_typename' from its declaration image"),
        "expected import from declaration image:\n{}",
        imp.stderr
    );

    let imp_err = kiln(
        &d,
        &[
            "-v",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fmodule-file=out_of_line_using_typename=m.pcm",
            "imp_err.cpp",
        ],
    );
    assert_eq!(imp_err.code, 1, "expected empty-pack error:\n{}", imp_err.stderr);
    assert!(
        imp_err.stderr.contains("imported 'out_of_line_using_typename' from its declaration image"),
        "expected import from declaration image:\n{}",
        imp_err.stderr
    );
    assert!(
        imp_err
            .stderr
            .contains("error: member using declaration 'In' instantiates to an empty pack"),
        "unexpected importer error:\n{}",
        imp_err.stderr
    );

    let pre_wr = kiln(
        &d,
        &[
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "--precompile",
            "-x",
            "c++-module",
            "m.cppm",
            "-o",
            "m_wr.pcm",
        ],
    );
    assert_eq!(pre_wr.code, 0, "written-refs module precompile failed:\n{}", pre_wr.stderr);
    assert!(
        pre_wr.stderr.contains("with a declaration image"),
        "expected written-refs declaration image:\n{}",
        pre_wr.stderr
    );
    let imp_wr = kiln(
        &d,
        &[
            "-v",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fkiln-written-refs",
            "-fmodule-file=out_of_line_using_typename=m_wr.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(imp_wr.code, 0, "written-refs importer failed:\n{}", imp_wr.stderr);
    assert!(
        imp_wr.stderr.contains("imported 'out_of_line_using_typename' from its declaration image"),
        "expected written-refs import from declaration image:\n{}",
        imp_wr.stderr
    );
}

/// WP-4861: alias templates directly inside `export` declarations enter their
/// own `Export` context during substitution (matching clang `CheckTemplateIdType`
/// where `isFileContext()` is `TranslationUnit | Namespace` only), so lambdas in
/// `export template<class T> using E = decltype([]{ ... });` and
/// `namespace N { export template<class T> using NE = decltype([]{ ... }); }`
/// number in the enclosing semantic TU / namespace stream with matching linkage
/// and `W1m` module prefix across both clang 19 and clang 22.
#[test]
fn wp4861_export_alias_lambda_numbering_matches_clang() {
    let d = scratch("wp4861-export-alias-lambda");
    let src = "export module m;
template<class T> using PlainL = decltype([]{ return 1; });
export template<class T> using ExpL = decltype([]{ return 2; });
export namespace EN {
  template<class T> using ENL = decltype([]{ return 4; });
}
namespace N {
  export template<class T> using NExpL = decltype([]{ return 5; });
}
template<class T> int use_type(T t) { return t(); }
export inline int inl_fn() {
  return use_type(PlainL<int>{})
    + use_type(ExpL<int>{})
    + use_type(EN::ENL<int>{})
    + use_type([]{ return 10; });
}
export int plain_fn() { return inl_fn(); }
export template<class U> int tmpl_fn() {
  return use_type(ExpL<U>{}) + use_type(N::NExpL<U>{});
}
template int tmpl_fn<int>();
template int tmpl_fn<long>();
";
    std::fs::write(d.join("m.cppm"), src).unwrap();

    for (compat, cc) in [(19u32, "clang++-19"), (22u32, "clang++-22")] {
        let ll = format!("m_{compat}.ll");
        ok(
            &d,
            &[
                "-std=c++23",
                &format!("-fclang-compat={compat}"),
                "-x",
                "c++-module",
                "-S",
                "-emit-llvm",
                "m.cppm",
                "-o",
                &ll,
            ],
        );
        let ir = std::fs::read_to_string(d.join(&ll)).unwrap();
        let mut k_syms: Vec<(String, String)> = ir_defined_symbols(&ir)
            .into_iter()
            .map(|(p, s)| (p.split_whitespace().next().unwrap_or("").to_string(), s))
            .collect();
        k_syms.sort();

        for expected in [
            ("linkonce_odr", "_ZNK1NW1mUlvE_clEv"),
            ("linkonce_odr", "_ZNK1NW1mUlvE0_clEv"),
            ("linkonce_odr", "_ZW1m8use_typeIN1NS_UlvE_EEiT_"),
            ("linkonce_odr", "_ZW1m8use_typeIN1NS_UlvE0_EEiT_"),
            ("linkonce_odr", "_ZZW1m6inl_fnvENKUlvE_clEv"),
            ("linkonce_odr", "_ZZW1m6inl_fnvENKUlvE0_clEv"),
            ("linkonce_odr", "_ZZW1m6inl_fnvENKUlvE1_clEv"),
            ("internal", "_ZNKUlvE_clEv"),
            ("internal", "_ZNKUlvE0_clEv"),
            ("internal", "_ZNK3$_0clEv"),
        ] {
            assert!(
                k_syms.iter().any(|(l, s)| l == expected.0 && s == expected.1),
                "compat {compat}: missing {expected:?} in {k_syms:?}"
            );
        }

        if Command::new(cc).arg("--version").output().is_ok_and(|o| o.status.success()) {
            let out = Command::new(cc)
                .current_dir(&d)
                .args([
                    "-std=c++23",
                    "-x",
                    "c++-module",
                    "-S",
                    "-emit-llvm",
                    "-O0",
                    "m.cppm",
                    "-o",
                    "-",
                ])
                .output()
                .unwrap();
            assert!(out.status.success(), "{cc} failed:\n{}", String::from_utf8_lossy(&out.stderr));
            let c_ir = String::from_utf8_lossy(&out.stdout);
            let mut c_syms: Vec<(String, String)> = ir_defined_symbols(&c_ir)
                .into_iter()
                .map(|(p, s)| (p.split_whitespace().next().unwrap_or("").to_string(), s))
                .collect();
            c_syms.sort();
            assert_eq!(k_syms, c_syms, "symbol/linkage mismatch vs {cc}");
        }
    }
}

/// WP-4861: closures in `export namespace N { ... }` and closures formed via
/// alias templates in `namespace N { export { ... } }` share one numbering
/// stream keyed by the namespace's primary declaration, producing distinct
/// `_ZNK1NW2mrUlvE_clEv` / `_ZNK1NW2mrUlvE0_clEv` symbols and exiting 12 at
/// both compat 19 and compat 22.
#[test]
fn wp4861_reopened_namespace_export_module_lambda_numbering() {
    let d = scratch("wp4861-reopened-ns-export-mod");
    let m_reopened = "export module mr;
export namespace N {
  template<class T = decltype([]{ return 1; })> struct A { int f() { return T{}(); } };
}
namespace N {
  export {
    template<class T> using LA = decltype([]{ return 2; });
  }
}
export template<class U> int tf() { return N::LA<U>{}(); }
export int run() { return N::A<>{}.f() * 10 + tf<int>(); }
";
    let main_reopened = "import mr;\nint main() { return run(); }\n";
    std::fs::write(d.join("mr.cppm"), m_reopened).unwrap();
    std::fs::write(d.join("main_mr.cpp"), main_reopened).unwrap();

    for compat in [19u32, 22u32] {
        let ll = format!("mr_{compat}.ll");
        let compat_flag = format!("-fclang-compat={compat}");
        ok(
            &d,
            &[
                "-std=c++23",
                &compat_flag,
                "-x",
                "c++-module",
                "-S",
                "-emit-llvm",
                "mr.cppm",
                "-o",
                &ll,
            ],
        );
        let ir = std::fs::read_to_string(d.join(&ll)).unwrap();
        let k_syms: Vec<(String, String)> = ir_defined_symbols(&ir)
            .into_iter()
            .map(|(p, s)| (p.split_whitespace().next().unwrap_or("").to_string(), s))
            .collect();
        for expected in
            [("linkonce_odr", "_ZNK1NW2mrUlvE_clEv"), ("linkonce_odr", "_ZNK1NW2mrUlvE0_clEv")]
        {
            assert!(
                k_syms.iter().any(|(l, s)| l == expected.0 && s == expected.1),
                "compat {compat}: missing {expected:?} in {k_syms:?}"
            );
        }
        let pcm = format!("mr_{compat}.pcm");
        let mo = format!("mr_{compat}.o");
        let uo = format!("main_mr_{compat}.o");
        let exe = format!("run_mr_{compat}");
        ok(
            &d,
            &[
                "-std=c++23",
                &compat_flag,
                "-c",
                "-x",
                "c++-module",
                "mr.cppm",
                &format!("-fmodule-output={pcm}"),
                "-o",
                &mo,
            ],
        );
        ok(
            &d,
            &[
                "-std=c++23",
                &compat_flag,
                "-c",
                &format!("-fmodule-file=mr={pcm}"),
                "main_mr.cpp",
                "-o",
                &uo,
            ],
        );
        ok(&d, &[&mo, &uo, "-o", &exe]);
        let st = Command::new(d.join(&exe)).status().unwrap();
        assert_eq!(st.code(), Some(12), "compat {compat}: expected exit 12");
    }
}

/// WP-4861: BMI import (both declaration image and capsule replay) separates
/// reopened-namespace closure streams by module attachment and seeds imported
/// namespace closure numbers so global-module importers and module
/// implementation units never collide with imported module closures.
#[test]
fn wp4861_reopened_namespace_bmi_import_lambda_numbering() {
    let d = scratch("wp4861-reopened-ns-bmi-import");
    let m_iface = "export module m;
export namespace N {
  template<class T = decltype([]{ return 1; })> struct A { int f() { return T{}(); } };
  inline int fa() { return A<>{}.f(); }
  int fa_oob() { return A<>{}.f(); }
  template<class T = decltype([]{ return 3; })> struct C { int f() { return T{}(); } };
  int fb();
}
";
    let u_src = "import m;
namespace N {
  template<class T = decltype([]{ return 2; })> struct B { int f() { return T{}(); } };
}
int main() { return N::B<>{}.f() * 100 + N::fa() * 10 + N::C<>{}.f(); }
";
    let impl_src = "module m;
namespace N {
  template<class T = decltype([]{ return 2; })> struct B { int f() { return T{}(); } };
  int fb() { return B<>{}.f(); }
}
";
    let main_impl = "import m;\nint main() { return N::fa_oob() * 10 + N::fb(); }\n";
    std::fs::write(d.join("m.cppm"), m_iface).unwrap();
    std::fs::write(d.join("u.cpp"), u_src).unwrap();
    std::fs::write(d.join("m_impl.cpp"), impl_src).unwrap();
    std::fs::write(d.join("main_impl.cpp"), main_impl).unwrap();

    for (tag, bmi_flag) in [("image", "-fkiln-bmi-image"), ("replay", "-fno-kiln-bmi-image")] {
        let (pcm, mo) = (format!("m_{tag}.pcm"), format!("m_{tag}.o"));
        let mf = format!("-fmodule-file=m={pcm}");
        ok(
            &d,
            &[
                "-std=c++23",
                bmi_flag,
                "-c",
                "-x",
                "c++-module",
                "m.cppm",
                &format!("-fmodule-output={pcm}"),
                "-o",
                &mo,
            ],
        );
        let u_ll = format!("u_{tag}.ll");
        ok(&d, &["-std=c++23", bmi_flag, &mf, "-S", "-emit-llvm", "u.cpp", "-o", &u_ll]);
        let u_syms: Vec<String> =
            ir_defined_symbols(&std::fs::read_to_string(d.join(&u_ll)).unwrap())
                .into_iter()
                .map(|(_, s)| s)
                .collect();
        for expected in [
            "_ZN1N1BINS_UlvE_EE1fEv",
            "_ZNK1NUlvE_clEv",
            "_ZN1NW1m1AINS_S0_UlvE_EE1fEv",
            "_ZNK1NW1mUlvE_clEv",
            "_ZN1NW1m1CINS_S0_UlvE1_EE1fEv",
            "_ZNK1NW1mUlvE1_clEv",
        ] {
            assert!(
                u_syms.iter().any(|s| s == expected),
                "{tag} u.cpp: missing {expected} in {u_syms:?}"
            );
        }
        assert!(
            !u_syms.iter().any(|s| s == "_ZNK1NUlvE0_clEv"),
            "{tag} u.cpp: C<> closure must attach to module m, not global module: {u_syms:?}"
        );
        let (uo, u_exe) = (format!("u_{tag}.o"), format!("u_{tag}"));
        ok(&d, &["-std=c++23", bmi_flag, "-c", &mf, "u.cpp", "-o", &uo]);
        ok(&d, &[&mo, &uo, "-o", &u_exe]);
        assert_eq!(Command::new(d.join(&u_exe)).status().unwrap().code(), Some(213));

        let impl_ll = format!("m_impl_{tag}.ll");
        ok(&d, &["-std=c++23", bmi_flag, &mf, "-S", "-emit-llvm", "m_impl.cpp", "-o", &impl_ll]);
        let impl_syms: Vec<String> =
            ir_defined_symbols(&std::fs::read_to_string(d.join(&impl_ll)).unwrap())
                .into_iter()
                .map(|(_, s)| s)
                .collect();
        // `fa()` consumes `UlvE_` and `fa_oob()` consumes `UlvE0_` in `m.pcm`,
        // so `m_impl.cpp`'s `B<>` advances to `UlvE1_` in both image and replay
        // modes without colliding with either imported closure.
        assert!(
            impl_syms.iter().any(|s| s == "_ZNK1NW1mUlvE1_clEv"),
            "{tag} m_impl.cpp: expected _ZNK1NW1mUlvE1_clEv in {impl_syms:?}"
        );
        let (io, mio, i_exe) =
            (format!("m_impl_{tag}.o"), format!("main_impl_{tag}.o"), format!("impl_{tag}"));
        ok(&d, &["-std=c++23", bmi_flag, "-c", &mf, "m_impl.cpp", "-o", &io]);
        ok(&d, &["-std=c++23", bmi_flag, "-c", &mf, "main_impl.cpp", "-o", &mio]);
        ok(&d, &[&mo, &io, &mio, "-o", &i_exe]);
        assert_eq!(Command::new(d.join(&i_exe)).status().unwrap().code(), Some(12));
    }
}

fn assert_ir_has_defined_symbols(ir_path: &Path, expected: &[&str], label: &str) {
    let syms: Vec<String> = ir_defined_symbols(&std::fs::read_to_string(ir_path).unwrap())
        .into_iter()
        .map(|(_, s)| s)
        .collect();
    for want in expected {
        assert!(syms.iter().any(|s| s == want), "{label}: missing {want} in {syms:?}");
    }
}

/// WP-4925: closures created when a non-module importer instantiates default
/// template arguments of an imported module's templates keep the defining
/// module's attachment (`W<mod>`) and match `clang++-19` and `clang++-22`.
#[test]
fn wp4925_imported_template_default_lambda_matches_clang_oracle() {
    let d = scratch("wp4925-no-a-oracle");
    let m_src = "export module m_no_a;
export namespace N {
  template<class T = decltype([]{ return 1; })> struct A { int f() { return T{}(); } };
  template<class T = decltype([]{ return 3; })> struct C { int f() { return T{}(); } };
  template<class T = decltype([]{ return 5; })> int fn() { return T{}(); }
  template<class T = decltype([]{ return 6; })> inline int vt = T{}();
  template<class T = decltype([]{ return 7; })> using LA_Def = T;
  template<auto F = []{ return 8; }> struct NTTP { int f() { return F(); } };
}
";
    let u_src = "import m_no_a;
namespace N {
  template<class T = decltype([]{ return 2; })> struct B { int f() { return T{}(); } };
}
int main() {
  return N::B<>{}.f() + N::C<>{}.f() + N::fn<>() + N::vt<> + N::LA_Def<>{}() + N::NTTP<>{}.f();
}
";
    std::fs::write(d.join("m_no_a.cppm"), m_src).unwrap();
    std::fs::write(d.join("u.cpp"), u_src).unwrap();
    let pre = [
        "-std=c++23",
        "-c",
        "-x",
        "c++-module",
        "m_no_a.cppm",
        "-fmodule-output=m_no_a.pcm",
        "-o",
        "m_no_a.o",
    ];
    ok(&d, &pre);
    ok(
        &d,
        &[
            "-std=c++23",
            "-fmodule-file=m_no_a=m_no_a.pcm",
            "-S",
            "-emit-llvm",
            "u.cpp",
            "-o",
            "u.ll",
        ],
    );
    let u_ir = std::fs::read_to_string(d.join("u.ll")).unwrap();
    let mut k_ul: Vec<String> = ir_defined_symbols(&u_ir)
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| s.contains("Ul"))
        .collect();
    k_ul.sort();
    for expected in [
        "_ZN1N1BINS_UlvE_EE1fEv",
        "_ZN1NW6m_no_a1CINS_S0_UlvE_EE1fEv",
        "_ZN1NW6m_no_a2fnINS_S0_UlvE0_EEEiv",
        "_ZN1NW6m_no_a4NTTPIXtlNS_S0_UlvE3_EEEE1fEv",
        "_ZNK1NUlvE_clEv",
        "_ZNK1NW6m_no_aUlvE0_clEv",
        "_ZNK1NW6m_no_aUlvE2_clEv",
        "_ZNK1NW6m_no_aUlvE3_clEv",
        "_ZNK1NW6m_no_aUlvE_clEv",
    ] {
        assert!(k_ul.iter().any(|s| s == expected), "missing {expected} in {k_ul:?}");
    }
    assert!(u_ir.contains("@_ZN1NW6m_no_a2vtINS_S0_UlvE1_EEE"), "missing vt in IR");
    ok(&d, &["-std=c++23", "-c", "-fmodule-file=m_no_a=m_no_a.pcm", "u.cpp", "-o", "u.o"]);
    ok(&d, &["m_no_a.o", "u.o", "-o", "run"]);
    assert_eq!(Command::new(d.join("run")).status().unwrap().code(), Some(31));

    for cc in ["clang++-19", "clang++-22"] {
        if Command::new(cc).arg("--version").output().is_ok_and(|o| o.status.success()) {
            let pcm = format!("{cc}_m_no_a.pcm");
            let pre = Command::new(cc)
                .current_dir(&d)
                .args(["-std=c++23", "--precompile", "m_no_a.cppm", "-o", &pcm])
                .output()
                .unwrap();
            assert!(pre.status.success(), "{cc}: {}", String::from_utf8_lossy(&pre.stderr));
            let mf = format!("-fmodule-file=m_no_a={pcm}");
            let out = Command::new(cc)
                .current_dir(&d)
                .args(["-std=c++23", "-O0", &mf, "-S", "-emit-llvm", "u.cpp", "-o", "-"])
                .output()
                .unwrap();
            assert!(out.status.success(), "{cc}: {}", String::from_utf8_lossy(&out.stderr));
            let mut c_ul: Vec<String> = ir_defined_symbols(&String::from_utf8_lossy(&out.stdout))
                .into_iter()
                .map(|(_, s)| s)
                .filter(|s| s.contains("Ul"))
                .collect();
            c_ul.sort();
            assert_eq!(k_ul, c_ul, "defined lambda symbols mismatch vs {cc}");
        }
    }
}

fn wp4925_check_matrix_mode(d: &Path, tag: &str, bmi_flag: &str) {
    let (pcm, mo) = (format!("m_{tag}.pcm"), format!("m_{tag}.o"));
    let (mf, out_pcm) = (format!("-fmodule-file=m={pcm}"), format!("-fmodule-output={pcm}"));
    ok(d, &["-std=c++23", bmi_flag, "-c", "-x", "c++-module", "m.cppm", &out_pcm, "-o", &mo]);

    let u_ll = format!("u_{tag}.ll");
    ok(d, &["-std=c++23", bmi_flag, &mf, "-S", "-emit-llvm", "u.cpp", "-o", &u_ll]);
    assert_ir_has_defined_symbols(
        &d.join(&u_ll),
        &[
            "_ZN1N1BINS_UlvE_EE1fEv",
            "_ZNK1NUlvE_clEv",
            "_ZN1N2GMINS_UlvE0_EE1fEv",
            "_ZNK1NUlvE0_clEv",
            "_ZN1N3GM1INS_UlvE1_EE1fEv",
            "_ZNK1NUlvE1_clEv",
            "_ZN1NW1m1CINS_S0_UlvE0_EE1fEv",
            "_ZNK1NW1mUlvE0_clEv",
            "_ZN1NW1m2fnINS_S0_UlvE1_EEEiv",
            "_ZNK1NW1mUlvE1_clEv",
            "_ZNK1NW1mUlvE3_clEv",
        ],
        &format!("{tag} u.cpp"),
    );
    let (uo, u_exe) = (format!("u_{tag}.o"), format!("u_{tag}"));
    ok(d, &["-std=c++23", bmi_flag, "-c", &mf, "u.cpp", "-o", &uo]);
    ok(d, &[&mo, &uo, "-o", &u_exe]);
    assert_eq!(Command::new(d.join(&u_exe)).status().unwrap().code(), Some(59));

    let impl_ll = format!("m_impl_{tag}.ll");
    ok(d, &["-std=c++23", bmi_flag, &mf, "-S", "-emit-llvm", "m_impl.cpp", "-o", &impl_ll]);
    assert_ir_has_defined_symbols(
        &d.join(&impl_ll),
        &[
            "_ZN1NW1m1CINS_S0_UlvE0_EE1fEv",
            "_ZNK1NW1mUlvE0_clEv",
            "_ZN1NW1m5ImplBINS_S0_UlvE1_EE1fEv",
            "_ZNK1NW1mUlvE1_clEv",
            "_ZN1N2GMINS_UlvE_EE1fEv",
            "_ZNK1NUlvE_clEv",
        ],
        &format!("{tag} m_impl.cpp"),
    );

    let (m2_pcm, m2_o, m2_ll) =
        (format!("m2_{tag}.pcm"), format!("m2_{tag}.o"), format!("m2_{tag}.ll"));
    ok(
        d,
        &[
            "-std=c++23",
            bmi_flag,
            &mf,
            "-x",
            "c++-module",
            "-S",
            "-emit-llvm",
            "m2.cppm",
            "-o",
            &m2_ll,
        ],
    );
    assert_ir_has_defined_symbols(
        &d.join(&m2_ll),
        &[
            "_ZN1NW2m21DINS_S0_UlvE_EE1fEv",
            "_ZNK1NW2m2UlvE_clEv",
            "_ZN1NW2m29UseLA_DepIiNS_S0_UlvE0_EE1fEv",
            "_ZNK1NW2m2UlvE0_clEv",
            "_ZN1NW1m1CINS_S0_UlvE0_EE1fEv",
            "_ZNK1NW1mUlvE0_clEv",
            "_ZN1N2GMINS_UlvE_EE1fEv",
            "_ZNK1NUlvE_clEv",
        ],
        &format!("{tag} m2.cppm"),
    );

    let (io, maino, all_exe) =
        (format!("m_impl_{tag}.o"), format!("main_all_{tag}.o"), format!("all_{tag}"));
    let out_m2 = format!("-fmodule-output={m2_pcm}");
    let mf2 = format!("-fmodule-file=m2={m2_pcm}");
    ok(d, &["-std=c++23", bmi_flag, "-c", &mf, "m_impl.cpp", "-o", &io]);
    ok(
        d,
        &["-std=c++23", bmi_flag, "-c", "-x", "c++-module", &mf, "m2.cppm", &out_m2, "-o", &m2_o],
    );
    ok(d, &["-std=c++23", bmi_flag, "-c", &mf, &mf2, "main_all.cpp", "-o", &maino]);
    ok(d, &[&mo, &io, &m2_o, &maino, "-o", &all_exe]);
    assert_eq!(Command::new(d.join(&all_exe)).status().unwrap().code(), Some(73));
}

/// WP-4925: full module-attachment matrix with `A<>` instantiated in `m`, `C<>`
/// only in consumers, `extern "C++"` (block and braceless), `fn<>`, `vt<>`,
/// alias templates, and default function argument across non-module `u.cpp`,
/// module implementation unit `m_impl.cpp`, and another named module `m2.cppm`,
/// in both BMI modes.
#[test]
fn wp4925_imported_template_default_lambda_module_matrix() {
    let d = scratch("wp4925-full-matrix");
    std::fs::write(
        d.join("m.cppm"),
        "export module m;
export namespace N {
  template<class T = decltype([]{ return 1; })> struct A { int f() { return T{}(); } };
  template<class T = decltype([]{ return 3; })> struct C { int f() { return T{}(); } };
  extern \"C++\" {
    template<class T = decltype([]{ return 4; })> struct GM { int f() { return T{}(); } };
  }
  extern \"C++\" template<class T = decltype([]{ return 14; })>
  struct GM1 { int f() { return T{}(); } };
  template<class T = decltype([]{ return 5; })> int fn() { return T{}(); }
  template<class T = decltype([]{ return 6; })> inline int vt = T{}();
  template<class T = decltype([]{ return 7; })> using LA_Def = T;
  template<class T> using LA_Direct = decltype([]{ return 8; });
  inline int g(int x = []{ return 9; }()) { return x; }
  int fb();
}
export int fa() { return N::A<>{}.f(); }
",
    )
    .unwrap();
    std::fs::write(
        d.join("u.cpp"),
        "import m;
namespace N {
  template<class T = decltype([]{ return 2; })> struct B { int f() { return T{}(); } };
}
int main() {
  return N::B<>{}.f() + fa() + N::C<>{}.f() + N::GM<>{}.f() + N::GM1<>{}.f()
       + N::fn<>() + N::vt<> + N::LA_Def<>{}() + N::LA_Direct<int>{}() + N::g();
}
",
    )
    .unwrap();
    std::fs::write(
        d.join("m_impl.cpp"),
        "module m;
namespace N {
  template<class T = decltype([]{ return 20; })> struct ImplB { int f() { return T{}(); } };
  int fb() { return C<>{}.f() + ImplB<>{}.f() + GM<>{}.f(); }
}
",
    )
    .unwrap();
    std::fs::write(
        d.join("m2.cppm"),
        "export module m2;
import m;
export namespace N {
  template<class T = decltype([]{ return 30; })> struct D { int f() { return T{}(); } };
  template<class T, class U = LA_Direct<T>> struct UseLA_Dep { int f() { return U{}(); } };
}
export int m2_use() {
  return N::D<>{}.f() + N::UseLA_Dep<int>{}.f() + N::C<>{}.f() + N::GM<>{}.f();
}
",
    )
    .unwrap();
    std::fs::write(
        d.join("main_all.cpp"),
        "import m;\nimport m2;\nint main() { return fa() + N::fb() + m2_use(); }\n",
    )
    .unwrap();

    for (tag, bmi_flag) in [("image", "-fkiln-bmi-image"), ("replay", "-fno-kiln-bmi-image")] {
        wp4925_check_matrix_mode(&d, tag, bmi_flag);
    }
}

fn wp4925_check_kind2_ir_pair(d: &Path, extra: &[&str], src: &str, stem: &str, expected: &[&str]) {
    let img_ll = format!("{stem}_img.ll");
    let rep_ll = format!("{stem}_rep.ll");
    let mut img_args = vec!["-std=c++23", "-fkiln-bmi-image", "-fmodule-file=m_k2=m_k2_blank.pcm"];
    img_args.extend_from_slice(extra);
    img_args.extend_from_slice(&["-S", "-emit-llvm", src, "-o", &img_ll]);
    assert_eq!(image_notes(d, &img_args), ["note: imported 'm_k2' from its declaration image"]);

    let mut rep_args = vec!["-std=c++23", "-fno-kiln-bmi-image", "-fmodule-file=m_k2=m_k2.pcm"];
    rep_args.extend_from_slice(extra);
    rep_args.extend_from_slice(&["-S", "-emit-llvm", src, "-o", &rep_ll]);
    ok(d, &rep_args);

    let img = std::fs::read_to_string(d.join(&img_ll)).unwrap();
    let rep = std::fs::read_to_string(d.join(&rep_ll)).unwrap();
    assert!(img == rep, "{src} IR differs between kind-2 declaration image and replay");
    for want in expected {
        assert!(img.contains(want), "missing {want} in {src} kind-2 IR");
    }
}

/// WP-4925: kind-2 BMI declaration image round-trip (blanked source) vs
/// capsule replay for NTTP default template argument lambdas, verifying
/// identical LLVM IR and runtime across non-module and named-module importers.
#[test]
fn wp4925_imported_template_default_lambda_kind2_image_roundtrip() {
    let d = scratch("wp4925-kind2-image-roundtrip");
    std::fs::write(
        d.join("m_k2.cppm"),
        "export module m_k2;
export namespace N {
  template<auto F = []{ return 3; }> struct C { int f() { return F(); } };
  extern \"C++\" {
    template<auto F = []{ return 4; }> struct GM { int f() { return F(); } };
  }
  template<auto F = []{ return 5; }> int fn() { return F(); }
  template<auto F = []{ return 6; }> inline int vt = F();
}
",
    )
    .unwrap();
    std::fs::write(
        d.join("u_k2.cpp"),
        "import m_k2;
namespace N {
  template<auto F = []{ return 2; }> struct B { int f() { return F(); } };
}
int main() { return N::B<>{}.f() + N::C<>{}.f() + N::GM<>{}.f() + N::fn<>() + N::vt<>; }
",
    )
    .unwrap();
    std::fs::write(
        d.join("m2_k2.cppm"),
        "export module m2_k2;
import m_k2;
export namespace N {
  template<auto F = []{ return 10; }> struct D { int f() { return F(); } };
}
export int m2_k2_use() { return N::D<>{}.f() + N::C<>{}.f() + N::GM<>{}.f(); }
",
    )
    .unwrap();

    let pre = kiln(
        &d,
        &[
            "-std=c++23",
            "-v",
            "-fkiln-bmi-image",
            "-c",
            "-x",
            "c++-module",
            "m_k2.cppm",
            "-fmodule-output=m_k2.pcm",
            "-o",
            "m_k2.o",
        ],
    );
    assert_eq!(pre.code, 0, "{}", pre.stderr);
    assert!(pre.stderr.contains("with a declaration image of "), "{}", pre.stderr);
    blank_source(&d, "m_k2.pcm", "m_k2_blank.pcm");

    wp4925_check_kind2_ir_pair(
        &d,
        &[],
        "u_k2.cpp",
        "u_k2",
        &[
            "_ZN1N1BIXtlNS_UlvE_EEEE1fEv",
            "_ZN1N2GMIXtlNS_UlvE0_EEEE1fEv",
            "_ZN1NW4m_k21CIXtlNS_S0_UlvE_EEEE1fEv",
            "_ZN1NW4m_k22fnITnDaXtlNS_S0_UlvE0_EEEEEiv",
            "_ZNK1NW4m_k2UlvE_clEv",
            "_ZNK1NW4m_k2UlvE0_clEv",
            "_ZNK1NUlvE_clEv",
            "_ZNK1NUlvE0_clEv",
        ],
    );
    wp4925_check_kind2_ir_pair(
        &d,
        &["-x", "c++-module"],
        "m2_k2.cppm",
        "m2_k2",
        &[
            "_ZN1NW5m2_k21DIXtlNS_S0_UlvE_EEEE1fEv",
            "_ZN1NW4m_k21CIXtlNS_S0_UlvE_EEEE1fEv",
            "_ZN1N2GMIXtlNS_UlvE_EEEE1fEv",
        ],
    );

    let compile_u = [
        "-std=c++23",
        "-fkiln-bmi-image",
        "-c",
        "-fmodule-file=m_k2=m_k2_blank.pcm",
        "u_k2.cpp",
        "-o",
        "u_k2.o",
    ];
    ok(&d, &compile_u);
    ok(&d, &["m_k2.o", "u_k2.o", "-o", "run_k2"]);
    assert_eq!(Command::new(d.join("run_k2")).status().unwrap().code(), Some(20));
}

const WP4832_MOD: &str = "\
export module m;
export consteval int ce(int x) { return x; }
export namespace A {
    template<class T> constexpr int f(T) { static_assert(sizeof(T) == 0); return 1; }
    template<class T> int rt_f(T) { static_assert(sizeof(T) == 0); return 1; }
    template<class T> int g(T x) { return x + 10; }
    template<class T> constexpr int a(T x) { return ce(x); }
}
export namespace B {
    template<class T, class U> constexpr int f(T, U) { return 2; }
    template<class T, class U> int rt_f(T, U) { return 2; }
    template<class T, class U> int g(T x, U y) { return x + int(y) + 20; }
    template<class T, class U> constexpr int a(T, U) { return 2; }
}
using namespace A;
using namespace B;
export template<class P> constexpr P use_f() { P p = &f<int>; return p; }
export template<class P> P use_rt_f() { P p = &rt_f<int>; return p; }
export template<class P> P use_g() { P p = &g<int>; return p; }
export template<class P> constexpr P use_a() { P p = &a<int>; return p; }
export struct S {
    template<class T> static constexpr int sf(T) { static_assert(sizeof(T) == 0); return 1; }
    template<class T, class U> static constexpr int sf(T, U) { return 2; }
    template<class T> constexpr int mf(T) const { static_assert(sizeof(T) == 0); return 1; }
    template<class T, class U> constexpr int mf(T, U) const { return 2; }
};
export template<class P> constexpr P use_sf() { P p = &S::sf<int>; return p; }
export template<class P> constexpr P use_mf() { P p = &S::mf<int>; return p; }
";

const WP4832_IMP: &str = "\
import m;
static_assert(use_f<int(*)(int, long)>()(1, 2L) == 2);
static_assert(use_a<int(*)(int, long)>()(1, 2L) == 2);
static_assert(use_sf<int(*)(int, long)>()(1, 2L) == 2);
constexpr S s{};
static_assert((s.*use_mf<int(S::*)(int, long) const>())(1, 2L) == 2);
int main() {
    if (use_f<int(*)(int, long)>()(1, 2L) != 2) return 1;
    if (use_rt_f<int(*)(int, long)>()(1, 2L) != 2) return 2;
    if (use_g<int(*)(int)>()(1) != 11) return 3;
    if (use_g<int(*)(int, long)>()(1, 2L) != 23) return 4;
    if (use_a<int(*)(int, long)>()(1, 2L) != 2) return 5;
    return 0;
}
";

/// WP-4832: retargeting an early-resolved `&f<int>` imported from a BMI
/// declaration image (or capsule replay) must not instantiate the early
/// specialization's definition, while non-retargeted `&g<int>` / `&f<int>` is
/// still instantiated and linked/run cleanly, and non-retargeted `&a<int>`
/// escalates to immediate and diagnoses in the importer.
#[test]
fn exported_template_retargeted_template_id_not_instantiated_bmi_image() {
    let d = scratch("wp4832-over-over-retarget-bmi");
    std::fs::write(d.join("m.cppm"), WP4832_MOD).unwrap();
    std::fs::write(d.join("imp.cpp"), WP4832_IMP).unwrap();
    std::fs::write(
        d.join("neg.cpp"),
        "import m;\nint main() { return use_f<int(*)(int)>()(1); }\n",
    )
    .unwrap();
    std::fs::write(
        d.join("neg_imm.cpp"),
        "import m;\nusing namespace A;\nusing namespace B;\nauto p = &a<int>;\n",
    )
    .unwrap();

    let pre = kiln(
        &d,
        &["-v", "-fkiln-bmi-image", "--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"],
    );
    assert_eq!(pre.code, 0, "precompile failed:\n{}", pre.stderr);
    assert!(pre.stderr.contains("with a declaration image"), "expected image:\n{}", pre.stderr);
    ok(&d, &["-c", "m.pcm", "-o", "m.o"]);

    for (flag, tag) in [("-fkiln-bmi-image", "img"), ("-fno-kiln-bmi-image", "replay")] {
        let obj = format!("imp_{tag}.o");
        let exe = format!("prog_{tag}");
        let imp = kiln(&d, &["-v", "-c", flag, "-fmodule-file=m=m.pcm", "imp.cpp", "-o", &obj]);
        assert_eq!(imp.code, 0, "{tag} importer failed:\n{}", imp.stderr);
        if tag == "img" {
            assert!(
                imp.stderr.contains("imported 'm' from its declaration image"),
                "expected declaration image import:\n{}",
                imp.stderr
            );
        }
        ok(&d, &["m.o", &obj, "-o", &exe]);
        let run = Command::new(d.join(&exe)).output().unwrap();
        assert!(run.status.success(), "{exe} exited with {:?}", run.status);
    }

    // Negative control: non-retargeted `&f<int>` MUST still instantiate A::f<int>.
    let neg = kiln(&d, &["-fsyntax-only", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "neg.cpp"]);
    assert_ne!(neg.code, 0, "expected non-retargeted use_f<int(*)(int)> to fail");
    assert!(
        neg.stderr.contains("static assertion failed"),
        "expected static_assert from A::f<int>:\n{}",
        neg.stderr
    );

    // Negative control: non-retargeted `&a<int>` escalates to immediate in the importer.
    let neg_imm =
        kiln(&d, &["-fsyntax-only", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "neg_imm.cpp"]);
    assert_ne!(neg_imm.code, 0, "expected non-retargeted &a<int> to fail");
    assert!(
        neg_imm.stderr.contains("cannot take address of immediate function"),
        "expected immediate-function address error for A::a<int>:\n{}",
        neg_imm.stderr
    );
}

/// WP-4832: transitive re-export (`base` -> `mid` -> `imp`) preserves deferred
/// provisional template-id use behavior across declaration images.
#[test]
fn exported_template_retargeted_template_id_transitive_bmi_image() {
    let d = scratch("wp4832-over-over-retarget-transitive-bmi");
    std::fs::write(
        d.join("base.cppm"),
        WP4832_MOD.replace("export module m;", "export module base;"),
    )
    .unwrap();
    std::fs::write(d.join("mid.cppm"), "export module mid;\nexport import base;\n").unwrap();
    std::fs::write(d.join("imp.cpp"), WP4832_IMP.replace("import m;", "import mid;")).unwrap();
    std::fs::write(
        d.join("neg.cpp"),
        "import mid;\nint main() { return use_f<int(*)(int)>()(1); }\n",
    )
    .unwrap();
    std::fs::write(
        d.join("neg_imm.cpp"),
        "import mid;\nusing namespace A;\nusing namespace B;\nauto p = &a<int>;\n",
    )
    .unwrap();

    let pre_base = kiln(
        &d,
        &[
            "-v",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "base.cppm",
            "-o",
            "base.pcm",
        ],
    );
    assert_eq!(pre_base.code, 0, "base precompile failed:\n{}", pre_base.stderr);
    assert!(
        pre_base.stderr.contains("with a declaration image"),
        "expected base image:\n{}",
        pre_base.stderr
    );
    ok(&d, &["-c", "base.pcm", "-o", "base.o"]);

    let pre_mid = kiln(
        &d,
        &[
            "-v",
            "-fkiln-bmi-image",
            "--precompile",
            "-fmodule-file=base=base.pcm",
            "-x",
            "c++-module",
            "mid.cppm",
            "-o",
            "mid.pcm",
        ],
    );
    assert_eq!(pre_mid.code, 0, "mid precompile failed:\n{}", pre_mid.stderr);
    assert!(
        pre_mid.stderr.contains("with a declaration image"),
        "expected mid image:\n{}",
        pre_mid.stderr
    );
    ok(&d, &["-c", "-fmodule-file=base=base.pcm", "mid.pcm", "-o", "mid.o"]);

    let imp = kiln(
        &d,
        &[
            "-v",
            "-c",
            "-fkiln-bmi-image",
            "-fmodule-file=base=base.pcm",
            "-fmodule-file=mid=mid.pcm",
            "imp.cpp",
            "-o",
            "imp.o",
        ],
    );
    assert_eq!(imp.code, 0, "transitive importer failed:\n{}", imp.stderr);
    assert!(
        imp.stderr.contains("imported 'base' from its declaration image")
            && imp.stderr.contains("imported 'mid' from its declaration image"),
        "expected import of base and mid from declaration images:\n{}",
        imp.stderr
    );
    ok(&d, &["base.o", "mid.o", "imp.o", "-o", "prog"]);
    let run = Command::new(d.join("prog")).output().unwrap();
    assert!(run.status.success(), "transitive prog exited with {:?}", run.status);

    for (src, needle) in [
        ("neg.cpp", "static assertion failed"),
        ("neg_imm.cpp", "cannot take address of immediate function"),
    ] {
        let neg = kiln(
            &d,
            &[
                "-fsyntax-only",
                "-fkiln-bmi-image",
                "-fmodule-file=base=base.pcm",
                "-fmodule-file=mid=mid.pcm",
                src,
            ],
        );
        assert_ne!(neg.code, 0, "expected transitive {src} to fail");
        assert!(neg.stderr.contains(needle), "expected {needle:?} in {src}:\n{}", neg.stderr);
    }
}

const WP4841_MOD: &str = "\
export module m4841;
export consteval int ce_auto(int x) { return x; }
export namespace A {
  template<class T> constexpr auto h(T) { static_assert(sizeof(T) == 0); return 1; }
  template<class T> auto rt_h(T) { static_assert(sizeof(T) == 0); return 1; }
  template<class T> constexpr auto ok_h(T) { return 1; }
  template<class T> constexpr auto esc_h(T x) { return ce_auto(x); }
}
export namespace B {
  template<class T, class U> constexpr auto h(T, U) { return 2; }
  template<class T, class U> auto rt_h(T, U) { return 2; }
  template<class T, class U> constexpr auto ok_h(T, U) { return 2; }
  template<class T, class U> constexpr auto esc_h(T, U) { return 2; }
}
export template<class P> constexpr P use_h() {
  using namespace A; using namespace B;
  P p = &h<int>;
  return p;
}
export template<class P> P use_rt_h() {
  using namespace A; using namespace B;
  P p = &rt_h<int>;
  return p;
}
export template<class P> constexpr P use_ok_h() {
  using namespace A; using namespace B;
  P p = &ok_h<int>;
  return p;
}
export template<class P> constexpr P use_esc_h() {
  using namespace A; using namespace B;
  P p = &esc_h<int>;
  return p;
}
";

const WP4841_IMP: &str = "\
import m4841;
using namespace A; using namespace B;
constexpr int (*hp)(int, long) = &h<int>;
static_assert(hp(1, 2L) == 2);
static_assert(use_h<int(*)(int, long)>()(1, 2L) == 2);
static_assert(use_esc_h<int(*)(int, long)>()(1, 2L) == 2);
static_assert(use_ok_h<int(*)(int)>()(1) == 1);
static_assert(use_ok_h<int(*)(int, long)>()(1, 2L) == 2);
auto ok_p = &ok_h<int>;
int main() {
  if (hp(1, 2L) != 2) return 1;
  if (use_rt_h<int(*)(int, long)>()(1, 2L) != 2) return 2;
  if (ok_p(1) != 1) return 3;
  if (use_esc_h<int(*)(int, long)>()(1, 2L) != 2) return 4;
  return 0;
}
";

/// WP-4841: deferred placeholder-return template-ids round-trip across BMI
/// declaration image and replay without instantiating the unselected candidate,
/// while no-target uses still deduce and diagnose body failures / escalation.
#[test]
fn exported_template_deduced_return_template_id_retarget_bmi_image() {
    let d = scratch("wp4841-deduced-return-retarget-bmi");
    std::fs::write(d.join("m4841.cppm"), WP4841_MOD).unwrap();
    std::fs::write(d.join("imp.cpp"), WP4841_IMP).unwrap();
    std::fs::write(
        d.join("neg_auto.cpp"),
        "import m4841;\nusing namespace A; using namespace B;\nauto p = &h<int>;\n",
    )
    .unwrap();
    std::fs::write(
        d.join("neg_imm.cpp"),
        "import m4841;\nusing namespace A; using namespace B;\nauto p = &esc_h<int>;\n",
    )
    .unwrap();

    let pre = kiln(
        &d,
        &[
            "-v",
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "m4841.cppm",
            "-o",
            "m4841.pcm",
        ],
    );
    assert_eq!(pre.code, 0, "precompile failed:\n{}", pre.stderr);
    assert!(
        pre.stderr.contains("with a declaration image"),
        "expected declaration image:\n{}",
        pre.stderr
    );
    ok(&d, &["-c", "m4841.pcm", "-o", "m4841.o"]);

    for (flag, tag) in [("-fkiln-bmi-image", "img"), ("-fno-kiln-bmi-image", "replay")] {
        let obj = format!("imp_{tag}.o");
        let exe = format!("prog_{tag}");
        let imp =
            kiln(&d, &["-v", "-c", flag, "-fmodule-file=m4841=m4841.pcm", "imp.cpp", "-o", &obj]);
        assert_eq!(imp.code, 0, "{tag} importer failed:\n{}", imp.stderr);
        if tag == "img" {
            assert!(
                imp.stderr.contains("imported 'm4841' from its declaration image"),
                "expected declaration image import:\n{}",
                imp.stderr
            );
        }
        ok(&d, &["m4841.o", &obj, "-o", &exe]);
        let run = Command::new(d.join(&exe)).output().unwrap();
        assert!(run.status.success(), "{exe} exited with {:?}", run.status);
    }

    for (src, needle) in [
        ("neg_auto.cpp", "static assertion failed"),
        ("neg_imm.cpp", "cannot take address of immediate function"),
    ] {
        let neg =
            kiln(&d, &["-fsyntax-only", "-fkiln-bmi-image", "-fmodule-file=m4841=m4841.pcm", src]);
        assert_ne!(neg.code, 0, "expected {src} to fail");
        assert!(neg.stderr.contains(needle), "expected {needle:?} in {src}:\n{}", neg.stderr);
    }
}

const WP4831_MOD: &str = "\
export module m;
export struct S {
    template<class T> static constexpr int sf(T) { return 1; }
    template<class T, class U> static constexpr int sf(T, U) { return 2; }
    template<class T, class U, class V> static constexpr int sf(T, U, V) { return 3; }

    template<class T> constexpr int mix2(T) const { return 50; }
    template<class T, class U> static constexpr int mix2(T, U) { return 60; }

    template<class P> constexpr P mem_this() const {
        P p = &this->sf<int>;
        return p;
    }
    template<class P> constexpr P mem_implicit() const {
        P p = &sf<int>;
        return p;
    }
};
export constexpr S gs{};
export template<class P> constexpr P g_obj() { S s{}; P p = &s.sf<int>; return p; }
export template<class P> constexpr P g_ptr() { S s{}; S *sp = &s; P p = &sp->sf<int>; return p; }
export template<class P> constexpr P g_qual() { S s{}; P p = &s.S::sf<int>; return p; }
export template<class P> constexpr P g_global() { P p = &gs.sf<int>; return p; }
export template<class P> constexpr P g_global_mix2() { P p = &gs.mix2<int>; return p; }
export template<class P> constexpr P g_mix2() { S s{}; P p = &s.mix2<int>; return p; }
export template<class P> constexpr int g_se(int a, long b) {
    int n = 0;
    P p = &(++n, S{}).sf<int>;
    return n * 10 + p(a, b);
}
export template<class P> constexpr int g_qual_se(int a, long b) {
    int n = 0;
    P p = &(++n, S{}).S::sf<int>;
    return n * 10 + p(a, b);
}
";

const WP4831_IMP: &str = "\
import m;
static_assert(g_obj<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_obj<int(*)(int)>()(1) == 1);
static_assert(g_ptr<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_qual<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_global<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_global<int(*)(int, long, double)>()(1, 2L, 3.0) == 3);
static_assert(g_global_mix2<int(*)(int, long)>()(1, 2L) == 60);
static_assert(g_mix2<int(*)(int, long)>()(1, 2L) == 60);
static_assert(gs.mem_this<int(*)(int, long)>()(1, 2L) == 2);
static_assert(gs.mem_implicit<int(*)(int, long)>()(1, 2L) == 2);
static_assert(g_se<int(*)(int, long)>(1, 2L) == 12);
static_assert(g_qual_se<int(*)(int, long)>(1, 2L) == 12);
";

/// WP-4831: `&s.sf<int>` (static member function template-id through an
/// object, pointer, qualified member access, global object, mixed static/
/// non-static overload set, or side-effecting base) inside an exported
/// template preserves its overload set across BMI declaration image import
/// (`COLD_TEMPLATE_ID_REF` / `OVL_MEMBER`) and retargets cleanly in the
/// importer.
#[test]
fn exported_template_member_template_id_object_address_bmi_image() {
    let d = scratch("wp4831-member-template-id-object-address-bmi");
    std::fs::write(d.join("m.cppm"), WP4831_MOD).unwrap();
    std::fs::write(d.join("imp.cpp"), WP4831_IMP).unwrap();

    let pre = kiln(
        &d,
        &["-v", "-fkiln-bmi-image", "--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"],
    );
    assert_eq!(pre.code, 0, "precompile failed:\n{}", pre.stderr);
    assert!(
        pre.stderr.contains("with a declaration image"),
        "expected declaration image:\n{}",
        pre.stderr
    );

    let imp =
        kiln(&d, &["-v", "-fsyntax-only", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "imp.cpp"]);
    assert_eq!(imp.code, 0, "BMI image importer failed:\n{}", imp.stderr);
    assert!(
        imp.stderr.contains("imported 'm' from its declaration image"),
        "expected import from declaration image:\n{}",
        imp.stderr
    );

    // Replay control must also accept identically.
    let replay =
        kiln(&d, &["-fsyntax-only", "-fno-kiln-bmi-image", "-fmodule-file=m=m.pcm", "imp.cpp"]);
    assert_eq!(replay.code, 0, "replay importer failed:\n{}", replay.stderr);

    // Written-references mode with invariant verification must also pass.
    let run_wr = |args: &[&str]| {
        let out = Command::new(kilnpp())
            .arg("-std=c++20")
            .args(args)
            .env("KILN_VERIFY_WRITTEN_REFS", "1")
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "kiln++ {args:?} failed:\n{err}");
        err
    };
    let pre_wr_err = run_wr(&[
        "-v",
        "-fkiln-bmi-image",
        "-fkiln-written-refs",
        "--precompile",
        "-x",
        "c++-module",
        "m.cppm",
        "-o",
        "m_wr.pcm",
    ]);
    assert!(pre_wr_err.contains("with a declaration image"), "expected image:\n{pre_wr_err}");
    let imp_wr_err = run_wr(&[
        "-v",
        "-fsyntax-only",
        "-fkiln-bmi-image",
        "-fkiln-written-refs",
        "-fmodule-file=m=m_wr.pcm",
        "imp.cpp",
    ]);
    assert!(
        imp_wr_err.contains("imported 'm' from its declaration image"),
        "expected import from image:\n{imp_wr_err}"
    );
}

/// WP-4842 (`[temp.arg.general]`, `[namespace.udecl]`): an exported class
/// template with `using typename T::In;` and an in-class use of a member
/// template whose default template argument names `In` or `In::k` preserves
/// its still-dependent default across BMI declaration-image export and import
/// and evaluates to the right values on instantiation.
#[test]
fn bmi_image_preserves_member_template_default_using_typename() {
    const MOD: &str = "\
export module mem_default_using;
export struct Base { struct In { static constexpr int k = 7; using type = short; }; };
export struct Base2 { struct In { static constexpr int k = 100; using type = long long; }; };
export template <class T> struct Box : T {
  using typename T::In;
  template <class U, int N = sizeof(U) + In::k> struct MemDep { static constexpr int v = N; };
  template <class U, int N = sizeof(U) + In::k> static constexpr int fn_dep() { return N; }
  template <class U, class V = typename In::type> struct TypeDep { static constexpr int v = sizeof(U) + sizeof(V); };
  template <class U, class V = In> struct DirectDep { using type = V; };
  static constexpr int w = MemDep<char>::v;
  static constexpr int w_fn = fn_dep<char>();
  static constexpr int w_type = TypeDep<char>::v;
  using direct_t = typename DirectDep<char>::type;
  int y = MemDep<char>::v;
};
";
    const IMP: &str = "\
import mem_default_using;
static_assert(Box<Base>::w == 8);
static_assert(Box<Base>::MemDep<char>::v == 8);
static_assert(Box<Base>::w_fn == 8);
static_assert(Box<Base>::w_type == 1 + static_cast<int>(sizeof(short)));
static_assert(__is_same(Box<Base>::direct_t, Base::In));
constexpr Box<Base> b1{};
static_assert(b1.y == 8);
static_assert(Box<Base2>::w == 101);
static_assert(Box<Base2>::MemDep<char>::v == 101);
constexpr Box<Base2> b2{};
static_assert(b2.y == 101);
";
    let d = scratch("wp4842-member-default-using-typename");
    std::fs::write(d.join("m.cppm"), MOD).unwrap();
    std::fs::write(d.join("imp.cpp"), IMP).unwrap();

    let pre = kiln(
        &d,
        &["-v", "-fkiln-bmi-image", "--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"],
    );
    assert_eq!(pre.code, 0, "precompile failed:\n{}", pre.stderr);
    assert!(
        pre.stderr.contains("with a declaration image"),
        "expected declaration image:\n{}",
        pre.stderr
    );

    let imp = kiln(
        &d,
        &[
            "-v",
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fmodule-file=mem_default_using=m.pcm",
            "imp.cpp",
        ],
    );
    assert_eq!(imp.code, 0, "importer failed:\n{}", imp.stderr);
    assert!(
        imp.stderr.contains("imported 'mem_default_using' from its declaration image"),
        "expected declaration-image import:\n{}",
        imp.stderr
    );
}

/// WP-4977: `InstState::deferred_default_uses` survives a kind-2 declaration
/// image round-trip (with the source blanked) for both default member
/// initializers and parameter default arguments, so generic lambdas and
/// function template specializations only referenced inside exported defaults
/// are instantiated and emitted when consumed by an importer.
#[test]
fn wp4977_declaration_image_deferred_default_uses() {
    let src = "\
export module img_def_uses;
export template<class T> T add_ten(T x) { return x + 10; }
export struct Box {
  int from_lam = [](auto x) { return x + 1; }(7);
  int from_tmpl = add_ten(5);
  int call_darg(int a = [](auto y) { return y * 2; }(6),
                int b = add_ten(3)) {
    return a + b;
  }
};
export int free_darg(int x = [](auto z) { return z + 4; }(9)) {
  return x;
}
";
    let run = "\
import img_def_uses;
extern \"C\" int printf(const char *, ...);
int main() {
  Box b{};
  int sum = b.from_lam + b.from_tmpl + b.call_darg() + free_darg();
  printf(\"%d\\n\", sum);
  return 0;
}
";
    let err = "import img_def_uses;\nstatic_assert(sizeof(Box) == 999);\n";
    // 8 + 15 + (12 + 13) + 13 = 61
    let (_dir, errs) = image_round_trip("wp4977-def-uses", "img_def_uses", src, run, err, "61\n");
    assert!(errs.contains("static assertion failed"), "{errs}");
}

/// WP-5824: the initializer of `v` relies on a key of its own module,
/// `Y<int>`'s constructor. The importer runs it again while it builds the
/// declaration image, before the module's keys arrive, so `RV` is charged
/// from the image and complete from the text of one and the same source (a
/// known limit that over-reports; also
/// `written_refs/extent-var-init-module-key-image.cpp`). `RW` reads a
/// variable of type `int` and is complete in both.
#[test]
fn a_variable_that_relies_on_a_key_of_its_module() {
    let d = scratch("module-key-certificates");
    let write = |n: &str, s: &str| std::fs::write(d.join(n), s).unwrap();
    write(
        "m.cppm",
        "export module m;
export template <int N> struct I { static constexpr int n = N; };
export template <class U> struct Y { int i; constexpr Y(U u) : i(u) {} };
export struct S { constexpr operator int() const { return Y<int>(2).i; } };
export template <class T> constexpr T v = S();
export template <class T> constexpr int w = S();
export constexpr int use() { return v<int> + w<int>; }
export inline constexpr int sum = use();
",
    );
    write(
        "u.cpp",
        "import m;
template <class T> using RV = I<v<T>>;
template <class T> using RW = I<w<T>>;
using rv = RV<int>;
using rw = RW<int>;
int a[sum];
static_assert(rv::n == 2 && rw::n == 2 && sizeof(a) == 4 * sizeof(int));
",
    );
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (image, rv) in [("-fkiln-bmi-image", "0"), ("-fno-kiln-bmi-image", "1")] {
            let run = |args: &[&str]| {
                let o = Command::new(kilnpp())
                    .args(["-std=c++20", "-fkiln-written-ref-keys", "-v", level, image])
                    .args(args)
                    .current_dir(&d)
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                let err = String::from_utf8_lossy(&o.stderr).into_owned();
                assert_eq!(o.status.code(), Some(0), "{level} {image}: {err}");
                (String::from_utf8_lossy(&o.stdout).into_owned(), err)
            };
            run(&["--precompile", "m.cppm", "-o", "m.pcm"]);
            let (out, err) = run(&[
                "-fsyntax-only",
                "-fkiln-dump-written-refs",
                "-fmodule-file=m=m.pcm",
                "u.cpp",
            ]);
            let used = err.contains("imported 'm' from its declaration image");
            assert_eq!(used, image == "-fkiln-bmi-image", "{level}: {err}");
            for (name, cert) in [("RV", rv), ("RW", "1")] {
                let key = format!("keys  key=alias:{name}@");
                let certs: Vec<&str> = out
                    .lines()
                    .filter(|l| l.starts_with(&key))
                    .filter_map(|l| Some(l.split_once(" cert=")?.1))
                    .collect();
                assert_eq!(certs, [cert], "{level} {image} {name}: {out}");
            }
        }
    }
}
