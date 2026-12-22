//! The preprocessing record across a PCH snapshot and module imports
//! (spec/pp.md "Preprocessing record", stage 4; WP-2113), end to end
//! through `kiln++`: a PCH built recording gives the consumer the record
//! of the same compile without the PCH, a PCH built without it leaves the
//! record `restored` with a note, a header unit's exports keep the unit's
//! keys, and a named module imported from its declaration image is named
//! by the record ([cpp.include], [cpp.import], [module.import]).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// A fresh scratch directory with `files`.
fn tree(name: &str, files: &[(&str, &str)]) -> scratch::ScratchDir {
    let d = scratch::scratch(name);
    for (f, t) in files {
        std::fs::write(d.join(f), t).unwrap();
    }
    d
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(dir: &Path, args: &[&str]) -> Out {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("XDG_CACHE_HOME", dir.join("cache"))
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

fn ok(dir: &Path, args: &[&str]) -> Out {
    let o = run(dir, args);
    assert_eq!(o.code, 0, "kiln++ {args:?}:\n{}", o.stderr);
    o
}

/// A header with every table: definitions, a function-like macro, a
/// condition reading macros, a query, a paste, push/pop and an include
/// guard.
const H: &str = "\
#ifndef H_H
#define H_H
#define A 1
#define F(x) (x + A)
#if defined(A) && A > 0
int h1 = F(2);
#endif
#if __has_include(<stddef.h>)
#define HAS 1
#endif
#pragma push_macro(\"A\")
#undef A
#define A 2
#pragma pop_macro(\"A\")
#define CAT(a, b) a##b
int CAT(x, y) = A;
#if 0
#include \"skipped_hdr.h\"
#endif
#endif
";

/// A main file going on from the header: a guarded `#include` skipped,
/// expansions and reads of the header's macros, an `#undef` of one.
const MAIN: &str = "\
#include \"h.h\"
#if A == 1 && HAS
int t1 = F(3) + CAT(x, y);
#endif
#undef F
#define F 7
int t2 = F;
";

/// `-fsyntax-only -fkiln-dump-pp-record t.cpp` with the PCH (its snapshot
/// loaded and checked to be restored), and the same compile with the
/// header as `-include`.
fn dumps(d: &Path) -> (Out, Out) {
    let snap = ok(
        d,
        &[
            "-include-pch",
            "h.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(snap.stderr.contains("snapshot matches; restoring it"), "{}", snap.stderr);
    let plain = ok(d, &["-include", "h.h", "-fkiln-dump-pp-record", "-fsyntax-only", "t.cpp"]);
    (snap, plain)
}

/// A PCH built recording carries the header's record, fate logs included
/// (WP-5043): the consumer's record is the record of the same compile with
/// `-include h.h`, entry for entry, and complete like it. Built with
/// `-fkiln-dump-pp-record` it is the same.
#[test]
fn pch_snapshot_carries_the_record() {
    let d = tree("on", &[("h.h", H), ("t.cpp", MAIN)]);
    for flag in ["-fkiln-pp-record", "-fkiln-dump-pp-record"] {
        let p = ok(
            &d,
            &[flag, "-fkiln-pch-snapshot=write", "-v", "-x", "c++-header", "h.h", "-o", "h.pch"],
        );
        assert!(p.stderr.contains("snapshot written"), "{}", p.stderr);
        let (snap, plain) = dumps(&d);
        assert!(!snap.stderr.contains("preprocessing record"), "{}", snap.stderr);
        assert_eq!(snap.stdout, plain.stdout, "{flag}");
        assert!(snap.stdout.ends_with("\nrecord complete\n"), "{}", snap.stdout);
        // The header's rows are there: its conditionals, its push/pop,
        // the main file's expansion of its macro and the skipped include.
        for line in [
            "pop h.h:",
            "query h.h:",
            "made h.h:",
            "skipped-inc h.h:",
            "inc t.cpp:0 include \"h.h\" name t.cpp:9..t.cpp:14 skipped-guard file h.h",
        ] {
            assert!(snap.stdout.contains(line), "{line}:\n{}", snap.stdout);
        }
        assert!(
            snap.stdout.lines().any(|l| l.starts_with("exp t.cpp:") && l.contains(" F def h.h:"))
        );
    }
}

/// A PCH built without the record restores all the same: the record of a
/// recording consumer is `restored (not-carried)`, with a `-v` note saying
/// why; and a consumer that does not record is unchanged by a PCH that has
/// one.
#[test]
fn pch_snapshot_without_the_record() {
    let d = tree("off", &[("h.h", H), ("t.cpp", MAIN)]);
    ok(&d, &["-fkiln-pch-snapshot=write", "-x", "c++-header", "h.h", "-o", "h.pch"]);
    let (snap, plain) = dumps(&d);
    assert!(
        snap.stderr.contains(
            "note: precompiled header 'h.pch': snapshot restored without its preprocessing record"
        ),
        "{}",
        snap.stderr
    );
    assert!(
        snap.stdout.ends_with("\nrecord incomplete: restored (not-carried, unseen-definition)\n"),
        "{}",
        snap.stdout
    );
    assert!(plain.stdout.ends_with("\nrecord complete\n"), "{}", plain.stdout);
    ok(
        &d,
        &[
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "h.h",
            "-o",
            "h.pch",
        ],
    );
    let args =
        ["-include-pch", "h.pch", "-fkiln-pch-snapshot=load", "-v", "-fsyntax-only", "t.cpp"];
    let o = ok(&d, &args);
    assert!(o.stderr.contains("snapshot matches; restoring it"), "{}", o.stderr);
    assert_eq!(o.stdout, "");
}

const HU: &str = "#ifndef HU_H\n#define HU_H\n#define HV 7\n#define G(x) x+1\n#endif\n";
const HU_USE: &str = "import \"hu.h\";\nint v = G(HV);\n#if HV == 7\nint w;\n#endif\n";

/// A header unit's exported macros keep the unit's keys: the importer's
/// expansions and reads name the definitions made in the unit, whether
/// the unit is built from source or read from its module file, and the
/// record is complete.
#[test]
fn header_unit_exports_keep_their_keys() {
    let d = tree("hu", &[("hu.h", HU), ("u.cpp", HU_USE)]);
    ok(&d, &["-std=c++20", "-fmodule-header", "hu.h"]);
    let dump = |extra: &[&str]| {
        let mut a = vec!["-std=c++20", "-fsyntax-only", "-fkiln-dump-pp-record"];
        a.extend_from_slice(extra);
        a.push("u.cpp");
        ok(&d, &a).stdout
    };
    for out in [dump(&["-fmodule-file=hu.pcm"]), dump(&[])] {
        assert!(out.ends_with("\nrecord complete\n"), "{out}");
        let exps: Vec<_> = out.lines().filter(|l| l.starts_with("exp u.cpp:")).collect();
        assert_eq!(exps.len(), 3, "{out}");
        assert!(exps[0].starts_with("exp u.cpp:23 G def hu.h:47 "), "{out}");
        assert!(exps[1].starts_with("exp u.cpp:25 HV def hu.h:34 "), "{out}");
        assert!(out.contains(" expanded HV hu.h:34 at u.cpp:34 "), "{out}");
    }
}

const N: &str = "export module N;\n#define NV 4\nexport int n = NV;\nexport struct S { int a; };\n";
const N_USE: &str = "import N;\n#define Z 1\nint v = n + Z;\nS s;\n";

/// A named module imported from its declaration image is not
/// preprocessed here: the record names the image and is `imported`.
/// Replayed from its capsule, the module's rows are recorded as source.
#[test]
fn named_module_image_is_named() {
    let d = tree("image", &[("n.cppm", N), ("u.cpp", N_USE)]);
    ok(&d, &["-std=c++20", "-fkiln-bmi-image", "--precompile", "n.cppm", "-o", "N.pcm"]);
    let args = |image: bool| {
        let mut a = vec!["-std=c++20", "-fsyntax-only", "-v", "-fkiln-dump-pp-record"];
        if image {
            a.push("-fkiln-bmi-image");
        }
        a.extend(["-fmodule-file=N=N.pcm", "u.cpp"]);
        a
    };
    let o = ok(&d, &args(true));
    assert!(o.stderr.contains("imported 'N' from its declaration image"), "{}", o.stderr);
    assert!(o.stdout.contains("\nimage u.cpp:7 N files n.cppm\n"), "{}", o.stdout);
    assert!(o.stdout.ends_with("\nrecord incomplete: imported\n"), "{}", o.stdout);
    let o = ok(&d, &args(false));
    assert!(!o.stdout.contains("\nimage "), "{}", o.stdout);
    assert!(o.stdout.contains("def n.cppm:25 NV file"), "{}", o.stdout);
    assert!(o.stdout.ends_with("\nrecord complete\n"), "{}", o.stdout);
}

/// A purview with nested expansions, argument copies, `#`, `##`,
/// `#undef` and redefinition, and an importer reading its exports.
const NM: &str = "\
export module NM;
#define ID(x) x
#define TWICE(x) x + x
#define STR(x) #x
#define CAT(a, b) a##b
#define K 1
export int CAT(n, 1) = TWICE(ID(K));
export const char *n2 = STR(K);
#undef K
#define K 2
export int n3 = ID(K);
";
const NM_USE: &str = "import NM;\n#define Z 1\nint v = n1 + n3 + Z;\n";

/// The dump's rows keyed in `file` (`<kind> <file>:<offset> ...`).
fn rows_in<'a>(dump: &'a str, file: &str) -> Vec<&'a str> {
    let key = format!("{file}:");
    dump.lines().filter(|l| l.split(' ').nth(1).is_some_and(|k| k.starts_with(&key))).collect()
}

/// A BMI carries no macro record (WP-5043, spec/modules.md 11.11): an
/// importer never preprocesses a named module's purview, so a client
/// reads the interface compile's record. Replayed from its capsule, the
/// purview's rows are that record's, key for key; imported from its
/// declaration image, nothing of it is recorded but the image row, and
/// the record is `imported`.
#[test]
fn purview_rows_are_the_interface_compiles() {
    let d = tree("purview", &[("n.cppm", NM), ("u.cpp", NM_USE)]);
    let iface = ok(&d, &["-std=c++20", "-fsyntax-only", "-fkiln-dump-pp-record", "n.cppm"]);
    assert!(iface.stdout.ends_with("\nrecord complete\n"), "{}", iface.stdout);
    let want = rows_in(&iface.stdout, "n.cppm");
    for kind in ["def ", "undef ", "exp ", "made "] {
        assert!(want.iter().any(|l| l.starts_with(kind)), "{kind}:\n{}", iface.stdout);
    }
    ok(&d, &["-std=c++20", "-fkiln-bmi-image", "--precompile", "n.cppm", "-o", "NM.pcm"]);
    let import = |image: bool| {
        let mut a = vec!["-std=c++20", "-fsyntax-only", "-fkiln-dump-pp-record"];
        if image {
            a.push("-fkiln-bmi-image");
        }
        a.extend(["-fmodule-file=NM=NM.pcm", "u.cpp"]);
        ok(&d, &a).stdout
    };
    let replay = import(false);
    assert_eq!(rows_in(&replay, "n.cppm"), want, "{replay}");
    assert!(replay.ends_with("\nrecord complete\n"), "{replay}");
    let image = import(true);
    assert!(image.contains("\nimage u.cpp:7 NM files n.cppm"), "{image}");
    assert!(rows_in(&image, "n.cppm").is_empty(), "{image}");
    assert!(image.ends_with("\nrecord incomplete: imported\n"), "{image}");
}

/// WP-3729: `Structure` scope across PCH snapshots (same-scope, Full -> Structure
/// narrowing, Structure -> Full narrower-scope note) and invalid flag rejection.
#[test]
#[allow(clippy::too_many_lines)]
fn pch_snapshot_structure_scope_and_cross_scope() {
    let d = tree("struct-pch", &[("h.h", H), ("t.cpp", MAIN)]);

    // Invalid `-fkiln-pp-record=` value is rejected.
    let bad = run(&d, &["-fkiln-pp-record=bogus", "-fsyntax-only", "t.cpp"]);
    assert_ne!(bad.code, 0, "expected error for invalid scope");

    // Plain `-include h.h` dump in Structure scope is the reference.
    let plain_struct = ok(
        &d,
        &[
            "-include",
            "h.h",
            "-fkiln-pp-record=structure",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(plain_struct.stdout.ends_with("\nrecord complete\n"), "{}", plain_struct.stdout);
    for forbidden in ["def ", "undef ", "push ", "pop ", "exp ", "made ", "query ", "read "] {
        assert!(
            !plain_struct.stdout.lines().any(|l| l.starts_with(forbidden)),
            "unexpected `{forbidden}` in Structure dump:\n{}",
            plain_struct.stdout
        );
    }
    assert!(plain_struct.stdout.contains("skipped-inc h.h:"), "{}", plain_struct.stdout);
    assert!(
        plain_struct.stdout.contains(
            "inc t.cpp:0 include \"h.h\" name t.cpp:9..t.cpp:14 skipped-guard file h.h\n"
        ),
        "{}",
        plain_struct.stdout
    );

    // 1. Structure PCH -> Structure consumer: identical to `-include h.h`.
    let p = ok(
        &d,
        &[
            "-fkiln-pp-record=structure",
            "-fkiln-pch-snapshot=write",
            "-v",
            "-x",
            "c++-header",
            "h.h",
            "-o",
            "h.pch",
        ],
    );
    assert!(p.stderr.contains("snapshot written"), "{}", p.stderr);
    let same_scope = ok(
        &d,
        &[
            "-include-pch",
            "h.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-pp-record=structure",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(same_scope.stderr.contains("snapshot matches; restoring it"), "{}", same_scope.stderr);
    assert!(!same_scope.stderr.contains("preprocessing record"), "{}", same_scope.stderr);
    assert_eq!(same_scope.stdout, plain_struct.stdout);

    // 2. Structure PCH -> Full consumer: restores snapshot, emits note, record is `restored`.
    let wider_consumer = ok(
        &d,
        &[
            "-include-pch",
            "h.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(
        wider_consumer.stderr.contains("snapshot matches; restoring it"),
        "{}",
        wider_consumer.stderr
    );
    assert!(
        wider_consumer.stderr.contains("-fkiln-pp-record=structure"),
        "expected note mentioning structure scope:\n{}",
        wider_consumer.stderr
    );
    assert!(
        wider_consumer
            .stdout
            .ends_with("\nrecord incomplete: restored (structure-prefix, unseen-definition)\n"),
        "{}",
        wider_consumer.stdout
    );

    // 3. Full PCH -> Structure consumer: narrowed cleanly, identical to `-include h.h`.
    ok(
        &d,
        &[
            "-fkiln-pp-record=full",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "h.h",
            "-o",
            "h.pch",
        ],
    );
    let narrowed_consumer = ok(
        &d,
        &[
            "-include-pch",
            "h.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-pp-record=structure",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(
        narrowed_consumer.stderr.contains("snapshot matches; restoring it"),
        "{}",
        narrowed_consumer.stderr
    );
    assert!(
        !narrowed_consumer.stderr.contains("preprocessing record"),
        "{}",
        narrowed_consumer.stderr
    );
    assert_eq!(narrowed_consumer.stdout, plain_struct.stdout);
}

/// WP-3729: `Structure` scope with header-unit imports and named-module
/// declaration images (`images` kept for `inclusion_of`).
#[test]
fn structure_scope_modules_and_header_unit() {
    let d_hu = tree("struct-hu", &[("hu.h", HU), ("u.cpp", HU_USE)]);
    ok(&d_hu, &["-std=c++20", "-fmodule-header", "hu.h"]);
    for extra in [&["-fmodule-file=hu.pcm"][..], &[][..]] {
        let mut a = vec![
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-pp-record=structure",
            "-fkiln-dump-pp-record",
        ];
        a.extend_from_slice(extra);
        a.push("u.cpp");
        let out = ok(&d_hu, &a).stdout;
        assert!(out.ends_with("\nrecord complete\n"), "{out}");
        assert!(out.contains("inc u.cpp:0 header-import \"hu.h\""), "{out}");
        assert!(out.contains("cond hu.h:0 ifndef taken guard"), "{out}");
        for forbidden in ["def ", "exp ", "read "] {
            assert!(!out.lines().any(|l| l.starts_with(forbidden)), "{forbidden}:\n{out}");
        }
    }

    let d_img = tree("struct-image", &[("n.cppm", N), ("u.cpp", N_USE)]);
    ok(&d_img, &["-std=c++20", "-fkiln-bmi-image", "--precompile", "n.cppm", "-o", "N.pcm"]);
    let o_img = ok(
        &d_img,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-v",
            "-fkiln-bmi-image",
            "-fkiln-pp-record=structure",
            "-fkiln-dump-pp-record",
            "-fmodule-file=N=N.pcm",
            "u.cpp",
        ],
    );
    assert!(o_img.stderr.contains("imported 'N' from its declaration image"), "{}", o_img.stderr);
    assert!(o_img.stdout.contains("image u.cpp:7 N files n.cppm\n"), "{}", o_img.stdout);
    assert!(o_img.stdout.ends_with("\nrecord incomplete: imported\n"), "{}", o_img.stdout);
    assert!(!o_img.stdout.lines().any(|l| l.starts_with("def ") || l.starts_with("exp ")));

    let o_rep = ok(
        &d_img,
        &[
            "-std=c++20",
            "-fsyntax-only",
            "-fkiln-pp-record=structure",
            "-fkiln-dump-pp-record",
            "-fmodule-file=N=N.pcm",
            "u.cpp",
        ],
    );
    assert!(!o_rep.stdout.contains("image "), "{}", o_rep.stdout);
    assert!(!o_rep.stdout.lines().any(|l| l.starts_with("def ") || l.starts_with("exp ")));
    assert_eq!(o_rep.stdout, "record complete\n");
}

/// WP-3828: computed `#include` / `#embed` reads in both the PCH prefix and the
/// consumer survive PCH snapshot round-trip identically to `-include`, and are
/// dropped cleanly when narrowing a `Full` PCH to a `Structure` consumer.
#[test]
fn pch_snapshot_carries_computed_inclusion_reads() {
    let sub = "#ifndef SUB_H\n#define SUB_H\nint sub_v = 1;\n#endif\n";
    let hdr = "\
#ifndef PRE_H
#define PRE_H
#define SUB_HDR \"sub.h\"
#define PICK(x) x
#define LIM 2
#include SUB_HDR
#include PICK(SUB_HDR)
unsigned char pre_bytes[] = {
#embed \"data.bin\" limit(LIM)
};
#endif
";
    let main = "\
#include PICK(SUB_HDR)
#include \"pre.h\"
int use_v = sub_v + pre_bytes[0];
";
    let d =
        tree("inc-reads", &[("sub.h", sub), ("pre.h", hdr), ("data.bin", "ABCD"), ("t.cpp", main)]);
    let p = ok(
        &d,
        &[
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-v",
            "-x",
            "c++-header",
            "pre.h",
            "-o",
            "pre.pch",
        ],
    );
    assert!(p.stderr.contains("snapshot written"), "{}", p.stderr);

    let snap = ok(
        &d,
        &[
            "-include-pch",
            "pre.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(snap.stderr.contains("snapshot matches; restoring it"), "{}", snap.stderr);
    let plain = ok(&d, &["-include", "pre.h", "-fkiln-dump-pp-record", "-fsyntax-only", "t.cpp"]);
    assert_eq!(snap.stdout, plain.stdout);
    assert!(plain.stdout.ends_with("\nrecord complete\n"), "{}", plain.stdout);
    for needle in ["expanded SUB_HDR pre.h:", "expanded PICK pre.h:", "expanded LIM pre.h:"] {
        assert!(snap.stdout.contains(needle), "missing `{needle}`:\n{}", snap.stdout);
    }
    // Consumer's computed skipped-guard `#include PICK(SUB_HDR)` at t.cpp:0 carries PICK and SUB_HDR.
    let main_reads: Vec<&str> =
        snap.stdout.lines().filter(|l| l.starts_with("read t.cpp:0 ")).collect();
    assert_eq!(main_reads.len(), 2, "expected PICK and SUB_HDR reads at t.cpp:0:\n{}", snap.stdout);
    assert!(main_reads[0].contains(" expanded PICK "), "{}", main_reads[0]);
    assert!(main_reads[1].contains(" expanded SUB_HDR "), "{}", main_reads[1]);

    // Full PCH -> Structure consumer drops all `read ` lines cleanly.
    let narrowed = ok(
        &d,
        &[
            "-include-pch",
            "pre.pch",
            "-fkiln-pch-snapshot=load",
            "-fkiln-pp-record=structure",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(narrowed.stdout.ends_with("\nrecord complete\n"), "{}", narrowed.stdout);
    assert!(
        !narrowed.stdout.lines().any(|l| l.starts_with("read ")),
        "unexpected read line in Structure dump:\n{}",
        narrowed.stdout
    );
}

/// WP-3893 + WP-3894: `#line` rows + reads, `push_macro`/`pop_macro` reads
/// (including `XCAT(PUSH_IF_, A)`, `Left` reads, `reads_incomplete`), and O(1)
/// `push_of` when `Push` is in the PCH prefix and `Pop` is in the consumer TU
/// round-trip identically to `-include`, and narrow cleanly to `Structure`.
#[test]
#[allow(clippy::too_many_lines)]
fn pch_snapshot_carries_line_directives_push_of_and_stack_reads() {
    let hdr = "\
#ifndef PRE_STACK_H
#define PRE_STACK_H
#define M 1
#pragma push_macro(\"M\")
#define M 0
#define S \"M\"
#pragma push_macro(S)
#define PUSH_IF_1 _Pragma(\"push_macro(\\\"M\\\")\")
#define PUSH_IF_0
#define XCAT(a,b) CAT(a,b)
#define CAT(a,b) a##b
XCAT(PUSH_IF_, A)
#define PL 30
#line PL \"pre_virt.h\"
# 40 \"pre_gnu.h\"
#if 0
#line 999 \"dead_pre.h\"
#endif
#define E
#define A4 E E E E
#define A16 A4 A4 A4 A4
#define A64 A16 A16 A16 A16
#define A256 A64 A64 A64 A64
#define A1024 A256 A256 A256 A256
#define A4096 A1024 A1024 A1024 A1024
#define BIG A4096 A4096 A16 _Pragma(\"push_macro(\\\"OVF\\\")\")
BIG
#endif
";
    let main = "\
#pragma pop_macro(\"M\")
#pragma pop_macro(S)
#pragma pop_macro(\"M\")
#pragma pop_macro(\"OVF\")
#pragma pop_macro(\"NO_SUCH\")
#define ML 50
#line ML \"main_virt.cpp\"
int val = M;
";
    let d = tree("line-stack-reads", &[("pre.h", hdr), ("t.cpp", main)]);
    let p = ok(
        &d,
        &[
            "-DA=1",
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-v",
            "-x",
            "c++-header",
            "pre.h",
            "-o",
            "pre.pch",
        ],
    );
    assert!(p.stderr.contains("snapshot written"), "{}", p.stderr);

    let snap = ok(
        &d,
        &[
            "-DA=1",
            "-include-pch",
            "pre.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(snap.stderr.contains("snapshot matches; restoring it"), "{}", snap.stderr);
    let plain =
        ok(&d, &["-DA=1", "-include", "pre.h", "-fkiln-dump-pp-record", "-fsyntax-only", "t.cpp"]);
    assert_eq!(snap.stdout, plain.stdout);
    assert!(plain.stdout.ends_with("\nrecord complete\n"), "{}", plain.stdout);
    // Consumer pops match prefix pushes (`push pre.h:...`), `XCAT` reads carry `A`,
    // overflow carries `incomplete`, and `#line` rows + reads are present (no skipped `#line`).
    for needle in [
        "push pre.h:",
        "expanded A command-line:A",
        "expanded XCAT pre.h:",
        "expanded S pre.h:",
        " incomplete in i1\n",
        "line pre.h:",
        "line t.cpp:",
        "expanded PL pre.h:",
        "expanded ML t.cpp:",
        " unmatched\n",
    ] {
        assert!(snap.stdout.contains(needle), "missing `{needle}`:\n{}", snap.stdout);
    }
    assert!(!snap.stdout.contains("dead_pre.h"), "{}", snap.stdout);

    // Full PCH -> Structure consumer keeps `line` rows and drops `push`/`pop`/`read`/`reads`.
    let narrowed = ok(
        &d,
        &[
            "-DA=1",
            "-include-pch",
            "pre.pch",
            "-fkiln-pch-snapshot=load",
            "-fkiln-pp-record=structure",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(narrowed.stdout.ends_with("\nrecord complete\n"), "{}", narrowed.stdout);
    assert!(narrowed.stdout.contains("line pre.h:"), "{}", narrowed.stdout);
    assert!(narrowed.stdout.contains("line t.cpp:"), "{}", narrowed.stdout);
    for forbidden in ["push ", "pop ", "read ", "reads "] {
        assert!(
            !narrowed.stdout.lines().any(|l| l.starts_with(forbidden)),
            "unexpected `{forbidden}` in Structure dump:\n{}",
            narrowed.stdout
        );
    }
}

/// WP-3862 + WP-3865: PCH snapshot round-trip preserves `Embedded` row's
/// `FileId` and `SkippedInclusion::resolution` (`Found`/`NotFound`/`Unresolved`),
/// and `-M` dependency output is not perturbed by `-fkiln-pp-record-resolve-skipped`.
#[test]
#[allow(clippy::too_many_lines)]
fn pch_snapshot_carries_embed_file_id_and_skipped_resolution() {
    let d = tree(
        "wp3862_3865",
        &[
            ("b.h", "inline int b_fn() { return 1; }\n"),
            ("only_skipped.h", "#error MUST_NOT_ENTER\n"),
            (
                "pre.h",
                "\
#ifndef PRE_H
#define PRE_H
#include \"b.h\"
const char emb[] = {
#embed \"b.h\"
};
#if 0
#include \"only_skipped.h\"
#include \"no_such.h\"
#include MACRO_HDR
#endif
#endif
",
            ),
            (
                "t.cpp",
                "\
#if 0
#include \"b.h\"
#endif
int use_it() { return b_fn() + emb[0]; }
",
            ),
        ],
    );

    // 1. `-M` dependency output is identical with `-fkiln-pp-record-resolve-skipped` on vs off
    //    (and never lists `only_skipped.h`!).
    let m_off = ok(&d, &["-M", "-include", "pre.h", "-Wno-c23-extensions", "t.cpp"]);
    let m_on = ok(
        &d,
        &[
            "-M",
            "-include",
            "pre.h",
            "-Wno-c23-extensions",
            "-fkiln-pp-record-resolve-skipped",
            "t.cpp",
        ],
    );
    assert_eq!(m_off.stdout, m_on.stdout);
    assert!(!m_on.stdout.contains("only_skipped.h"), "{}", m_on.stdout);

    // 2. PCH snapshot round-trip with `-fkiln-pp-record-resolve-skipped`.
    let p = ok(
        &d,
        &[
            "-Wno-c23-extensions",
            "-fkiln-pp-record-resolve-skipped",
            "-fkiln-pch-snapshot=write",
            "-v",
            "-x",
            "c++-header",
            "pre.h",
            "-o",
            "pre.pch",
        ],
    );
    assert!(p.stderr.contains("snapshot written"), "{}", p.stderr);

    let snap = ok(
        &d,
        &[
            "-Wno-c23-extensions",
            "-include-pch",
            "pre.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-pp-record-resolve-skipped",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert!(snap.stderr.contains("snapshot matches; restoring it"), "{}", snap.stderr);
    let plain = ok(
        &d,
        &[
            "-Wno-c23-extensions",
            "-include",
            "pre.h",
            "-fkiln-pp-record-resolve-skipped",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "t.cpp",
        ],
    );
    assert_eq!(snap.stdout, plain.stdout);
    assert!(plain.stdout.ends_with("\nrecord complete\n"), "{}", plain.stdout);
    assert!(snap.stdout.contains("embedded file b.h"), "{}", snap.stdout);
    assert!(
        snap.stdout.contains("include \"only_skipped.h\" header-name")
            && snap.stdout.contains(" file only_skipped.h "),
        "{}",
        snap.stdout
    );
    assert!(
        snap.stdout.contains("include \"no_such.h\" header-name")
            && snap.stdout.contains(" not-found "),
        "{}",
        snap.stdout
    );
    assert!(
        snap.stdout.contains("include \"b.h\" header-name") && snap.stdout.contains(" file b.h "),
        "{}",
        snap.stdout
    );
}

/// WP-3863: PCH snapshot, header units, and named modules match clang 19 & 22
/// for `#import` after `#include` (and `#include` after `#import`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp3863_import_after_include_pch_and_modules() {
    let d = tree(
        "wp3863",
        &[
            ("b.h", "inline int m() { return 1; }\n"),
            ("pch_inc.h", "#include \"b.h\"\n"),
            ("pch_imp.h", "#import \"b.h\"\n"),
            ("use_imp.cpp", "#import \"b.h\"\nint main() { return m(); }\n"),
            ("use_inc.cpp", "#include \"b.h\"\nint main() { return m(); }\n"),
            // Header units & named module
            ("hu_inc.h", "#include \"b.h\"\n"),
            ("hu_imp.h", "#import \"b.h\"\n"),
            (
                "hu_use_imp.cpp",
                "import \"hu_inc.h\";\n#import \"b.h\"\n#import \"hu_inc.h\"\nint main() { return m(); }\n",
            ),
            (
                "hu_use_inc.cpp",
                "import \"hu_imp.h\";\n#include \"b.h\"\nint main() { return m(); }\n",
            ),
            (
                "m.cppm",
                "module;\n#include \"b.h\"\nexport module M;\nexport int f() { return 2; }\n",
            ),
            ("m_use_imp.cpp", "import M;\n#import \"b.h\"\nint main() { return m() + f(); }\n"),
        ],
    );

    // 1. PCH `#include "b.h"` -> consumer `#import "b.h"` skips (and records `skipped-once`).
    ok(
        &d,
        &[
            "-Wno-import-preprocessor-directive-pedantic",
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "pch_inc.h",
            "-o",
            "pch_inc.pch",
        ],
    );
    let r = ok(
        &d,
        &[
            "-Wno-import-preprocessor-directive-pedantic",
            "-include-pch",
            "pch_inc.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "use_imp.cpp",
        ],
    );
    assert!(r.stderr.contains("snapshot matches; restoring it"), "{}", r.stderr);
    assert!(
        r.stdout.contains("import \"b.h\"") && r.stdout.contains("skipped-once file b.h"),
        "{}",
        r.stdout
    );

    // 2. PCH itself is unguarded `b.h` -> consumer `#import "b.h"` skips.
    ok(
        &d,
        &[
            "-Wno-import-preprocessor-directive-pedantic",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "b.h",
            "-o",
            "b.pch",
        ],
    );
    let r2 = ok(
        &d,
        &[
            "-Wno-import-preprocessor-directive-pedantic",
            "-include-pch",
            "b.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fsyntax-only",
            "use_imp.cpp",
        ],
    );
    assert!(r2.stderr.contains("snapshot matches; restoring it"), "{}", r2.stderr);

    // 3. PCH `#import "b.h"` -> consumer `#include "b.h"` skips.
    ok(
        &d,
        &[
            "-Wno-import-preprocessor-directive-pedantic",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "pch_imp.h",
            "-o",
            "pch_imp.pch",
        ],
    );
    let r3 = ok(
        &d,
        &[
            "-Wno-import-preprocessor-directive-pedantic",
            "-include-pch",
            "pch_imp.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fsyntax-only",
            "use_inc.cpp",
        ],
    );
    assert!(r3.stderr.contains("snapshot matches; restoring it"), "{}", r3.stderr);

    // 4. Header units (in-process): HU `#include "b.h"` -> `#import "b.h"` & `#import "hu_inc.h"` skip;
    //    HU `#import "b.h"` -> `#include "b.h"` skips!
    ok(
        &d,
        &[
            "-std=c++26",
            "-Wno-import-preprocessor-directive-pedantic",
            "-fsyntax-only",
            "hu_use_imp.cpp",
        ],
    );
    ok(
        &d,
        &[
            "-std=c++26",
            "-Wno-import-preprocessor-directive-pedantic",
            "-fsyntax-only",
            "hu_use_inc.cpp",
        ],
    );

    // 5. Named module GMF `#include "b.h"` -> consumer `#import "b.h"` ENTERS `b.h` (so `m()` is declared!).
    ok(&d, &["-std=c++26", "--precompile", "m.cppm", "-o", "m.pcm"]);
    ok(
        &d,
        &[
            "-std=c++26",
            "-Wno-import-preprocessor-directive-pedantic",
            "-fmodule-file=M=m.pcm",
            "-fsyntax-only",
            "m_use_imp.cpp",
        ],
    );
}

/// WP-3963 + WP-3970 + WP-3971: identical `-D_GNU_SOURCE` / `-D__STDC_HOSTED__=1`
/// provenance parity, skipped `#define`/`#undef` carriage across PCH snapshots,
/// and forced-include (`-include` / `-imacros` + transitive `#include`) provenance.
#[test]
#[allow(clippy::too_many_lines)]
fn pch_snapshot_carries_provenance_and_skipped_macros() {
    let d = tree(
        "wp3963-prov",
        &[
            (
                "pre.h",
                "\
#ifndef PRE_H
#define PRE_H
#ifdef _GNU_SOURCE
#define DEP_G 1
#endif
#if 0
#define SKIP_IN_PCH 1
#define SKIP_FN_PCH(x) (x)
#undef DEP_G
#endif
#include \"sub.h\"
#endif
",
            ),
            ("sub.h", "#define FROM_SUB 7\n"),
            (
                "main.cpp",
                "\
#ifndef DEP_G
#include \"own.h\"
#endif
#ifdef FROM_SUB
int ok = DEP_G + FROM_SUB;
#endif
",
            ),
            (
                "repro.cpp",
                "\
#ifdef _GNU_SOURCE
#define DEP_G 1
#endif
#ifndef DEP_G
#include \"own.h\"
#endif
#if __STDC_HOSTED__
#define DEP_H 1
#endif
#ifndef DEP_H
#include \"own2.h\"
#endif
int ok = DEP_G + DEP_H;
",
            ),
            ("imac.h", "int dropped_by_imacros;\n#define IMAC_M 5\n#undef _GNU_SOURCE\n"),
            (
                "use_imac.cpp",
                "\
#ifdef _GNU_SOURCE
#include \"own.h\"
#endif
#ifdef IMAC_M
int x = IMAC_M;
#endif
",
            ),
        ],
    );

    // 1. PCH carry of forced-include provenance + skipped `#define`/`#undef`.
    let p = ok(
        &d,
        &[
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-v",
            "-x",
            "c++-header",
            "pre.h",
            "-o",
            "pre.pch",
        ],
    );
    assert!(p.stderr.contains("snapshot written"), "{}", p.stderr);
    let snap = ok(
        &d,
        &[
            "-include-pch",
            "pre.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "main.cpp",
        ],
    );
    assert!(snap.stderr.contains("snapshot matches; restoring it"), "{}", snap.stderr);
    let plain =
        ok(&d, &["-include", "pre.h", "-fkiln-dump-pp-record", "-fsyntax-only", "main.cpp"]);
    assert_eq!(snap.stdout, plain.stdout);
    assert!(snap.stdout.contains("DEP_G forced-include prov cmdline,predefine"), "{}", snap.stdout);
    assert!(snap.stdout.contains("FROM_SUB forced-include prov cmdline"), "{}", snap.stdout);
    assert!(snap.stdout.contains("skipped-def pre.h:"), "{}", snap.stdout);
    assert!(snap.stdout.contains(" SKIP_FN_PCH fn prov cmdline dir "), "{}", snap.stdout);
    assert!(snap.stdout.contains("skipped-undef pre.h:"), "{}", snap.stdout);

    // 2. WP-3963: identical `-D_GNU_SOURCE` and `-D__STDC_HOSTED__=1` give the
    //    exact same pp-record dump as omitting them.
    let base_dump = ok(&d, &["-fkiln-dump-pp-record", "-fsyntax-only", "repro.cpp"]).stdout;
    let gnu_dump =
        ok(&d, &["-D_GNU_SOURCE", "-fkiln-dump-pp-record", "-fsyntax-only", "repro.cpp"]).stdout;
    let hosted_dump = ok(
        &d,
        &[
            "-D__STDC_HOSTED__=1",
            "-Wno-builtin-macro-redefined",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "repro.cpp",
        ],
    )
    .stdout;
    assert_eq!(gnu_dump, base_dump);
    assert_eq!(hosted_dump, base_dump);
    assert!(base_dump.contains("DEP_G file prov predefine"), "{base_dump}");
    assert!(base_dump.contains("ifndef not-taken prov predefine"), "{base_dump}");
    assert!(!base_dump.contains("cmdline"), "{base_dump}");

    // Non-identical `-D_GNU_SOURCE=2` switches DEP_G to cmdline provenance!
    let diff_dump =
        ok(&d, &["-D_GNU_SOURCE=2", "-fkiln-dump-pp-record", "-fsyntax-only", "repro.cpp"]).stdout;
    assert!(diff_dump.contains("DEP_G file prov cmdline "), "{diff_dump}");

    // 3. WP-3971: `-imacros` `#define` and `#undef` get `forced-include prov cmdline`
    //    and propagate `cmdline` to `#ifdef _GNU_SOURCE` / `#ifdef IMAC_M`.
    let imac_dump =
        ok(&d, &["-imacros", "imac.h", "-fkiln-dump-pp-record", "-fsyntax-only", "use_imac.cpp"])
            .stdout;
    assert!(imac_dump.contains("IMAC_M forced-include prov cmdline"), "{imac_dump}");
    assert!(
        imac_dump.contains("_GNU_SOURCE forced-include prov cmdline ends predefined:_GNU_SOURCE"),
        "{imac_dump}"
    );
    assert!(imac_dump.contains("ifdef not-taken prov cmdline"), "{imac_dump}");
    assert!(imac_dump.contains("ifdef taken prov cmdline"), "{imac_dump}");
}

/// Round-2 provenance tables (`skipped_macro_prov`, `push_prov`, `once_prov`)
/// survive PCH snapshot round-trips with byte-identical `-fkiln-dump-pp-record`
/// output vs plain `-include`.
#[test]
fn pch_snapshot_carries_r2_provenance_tables() {
    let d = tree(
        "wp3963-r2-carry",
        &[
            ("once.h", "#pragma once\nint from_once;\n"),
            ("guard.h", "#ifndef G_H\n#define G_H 1\nint from_guard;\n#endif\n"),
            (
                "pre.h",
                "\
#include \"once.h\"
#include \"guard.h\"
#ifdef _GNU_SOURCE
#define SKIPPED_G 1
#endif
#pragma push_macro(\"_GNU_SOURCE\")
#define _GNU_SOURCE 2
",
            ),
            (
                "main.cpp",
                "\
#include \"once.h\"
#include \"guard.h\"
#ifndef SKIPPED_G
int a = 1;
#endif
#pragma pop_macro(\"_GNU_SOURCE\")
#ifdef _GNU_SOURCE
int b = 1;
#endif
",
            ),
        ],
    );

    let p = ok(
        &d,
        &[
            "-U_GNU_SOURCE",
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-v",
            "-x",
            "c++-header",
            "pre.h",
            "-o",
            "pre.pch",
        ],
    );
    assert!(p.stderr.contains("snapshot written"), "{}", p.stderr);

    let snap = ok(
        &d,
        &[
            "-U_GNU_SOURCE",
            "-include-pch",
            "pre.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "main.cpp",
        ],
    );
    assert!(snap.stderr.contains("snapshot matches; restoring it"), "{}", snap.stderr);

    let plain = ok(
        &d,
        &[
            "-U_GNU_SOURCE",
            "-include",
            "pre.h",
            "-fkiln-dump-pp-record",
            "-fsyntax-only",
            "main.cpp",
        ],
    );
    assert_eq!(snap.stdout, plain.stdout);

    // MED-4: SkippedOnce (`#pragma once`) and SkippedGuard in consumer inherit `prov cmdline` from PCH.
    assert!(snap.stdout.contains("skipped-once file once.h prov cmdline"), "{}", snap.stdout);
    assert!(
        snap.stdout.contains("skipped-guard file guard.h guard guard.h:20 prov cmdline"),
        "{}",
        snap.stdout
    );
    // HIGH-1: `#ifndef SKIPPED_G` in consumer gets `prov cmdline` from skipped `#define` in PCH.
    assert!(snap.stdout.contains("ifndef taken prov cmdline"), "{}", snap.stdout);
    // MED-2: `#ifdef _GNU_SOURCE` after `pop_macro` in consumer gets `prov cmdline` from PCH `push_macro`.
    assert!(snap.stdout.contains("ifdef not-taken prov cmdline"), "{}", snap.stdout);
}

/// WP-4075: `-fkiln-dump-pp-record` and PCH snapshots preserve the spelling and
/// macro locations of macro-produced `_Pragma("once")` (`vh` macro body and
/// `vj` macro argument under `#if`) alongside literal `#pragma once` and
/// literal `_Pragma("once")` controls, in both `Full` and `Structure` scopes.
#[test]
fn wp4075_pch_and_dump_preserve_macro_once_locations() {
    let d = tree(
        "wp4075_once",
        &[
            ("owned.h", "#define ONCE_HERE _Pragma(\"once\")\n#define PASS(x) x\n"),
            ("vh.h", "ONCE_HERE\nint vh_f();\n"),
            ("vj.h", "#if 1\nPASS(_Pragma(\"once\"))\n#endif\nint vj_f();\n"),
            ("lit_hash.h", "#pragma once\nint lit_hash_f();\n"),
            ("lit_op.h", "_Pragma(\"once\")\nint lit_op_f();\n"),
            (
                "pre.h",
                "#include \"owned.h\"\n#include \"vh.h\"\n#include \"vj.h\"\n\
                 #include \"lit_hash.h\"\n#include \"lit_op.h\"\n",
            ),
            (
                "main.cpp",
                "#include \"vh.h\"\n#include \"vj.h\"\n#include \"lit_hash.h\"\n\
                 #include \"lit_op.h\"\nint ok = 1;\n",
            ),
        ],
    );
    let full_expected = [
        "once vh.h:0 spelling owned.h:18 at vh.h:0:b0 in i3",
        "once vj.h:6 spelling vj.h:11 at vj.h:6:a0@b0[0]<vj.h:11 in i4",
        "once lit_hash.h:0 in i5",
        "once lit_op.h:0 in i6",
    ];
    let struct_expected = [
        "once vh.h:0 spelling owned.h:18 in i3",
        "once vj.h:6 spelling vj.h:11 in i4",
        "once lit_hash.h:0 in i5",
        "once lit_op.h:0 in i6",
    ];

    for (scope_flag, want) in
        [("-fkiln-pp-record=full", full_expected), ("-fkiln-pp-record=structure", struct_expected)]
    {
        let p = ok(
            &d,
            &[
                scope_flag,
                "-fkiln-pch-snapshot=write",
                "-v",
                "-x",
                "c++-header",
                "pre.h",
                "-o",
                "pre.pch",
            ],
        );
        assert!(p.stderr.contains("snapshot written"), "{}", p.stderr);
        let snap = ok(
            &d,
            &[
                "-include-pch",
                "pre.pch",
                "-fkiln-pch-snapshot=load",
                "-v",
                scope_flag,
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main.cpp",
            ],
        );
        assert!(snap.stderr.contains("snapshot matches; restoring it"), "{}", snap.stderr);
        let plain = ok(
            &d,
            &[
                "-include",
                "pre.h",
                scope_flag,
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main.cpp",
            ],
        );
        // A carried record, `Full` or `Structure`, is the `-include`
        // compile's (WP-5043: the fate logs are carried).
        assert_eq!(snap.stdout, plain.stdout, "{scope_flag}");
        assert!(plain.stdout.ends_with("\nrecord complete\n"), "{}", plain.stdout);
        let once_lines: Vec<_> = snap.stdout.lines().filter(|l| l.starts_with("once ")).collect();
        assert_eq!(once_lines, want);
    }

    // Also check `-E -fkiln-dump-pp-record` directly without PCH.
    let direct = ok(&d, &["-include", "pre.h", "-E", "-fkiln-dump-pp-record", "main.cpp"]);
    let direct_onces: Vec<_> = direct.stdout.lines().filter(|l| l.starts_with("once ")).collect();
    assert_eq!(direct_onces, full_expected);
}

/// WP-5183: PCH snapshot round-trip and driver `-fkiln-dump-pp-record` carry
/// `SkippedInclusion::guarded_by_has_include` (`has-include-guard`) alongside
/// `not-found` under both `-fclang-compat=19` and `-fclang-compat=22` (and on
/// real GCC 14 `<cstdint>` when present on the host).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5183_driver_has_include_guard_pch_and_cstdint() {
    let d = tree(
        "wp5183_guard",
        &[
            (
                "pre.h",
                "\
#ifndef PRE_H
#define PRE_H
#define HOSTED 1
#if !HOSTED && __has_include(<stdint-gcc-missing.h>)
#include <stdint-gcc-missing.h>
#endif
#if 0 || __has_include(<disj-missing.h>)
#include <disj-missing.h>
#endif
#endif
",
            ),
            (
                "main.cpp",
                "\
#if !HOSTED && (__has_include(<tail-guarded.h>) && defined(HOSTED))
#include <tail-guarded.h>
#endif
#if !__has_include(<tail-negated.h>) && 0
#include <tail-negated.h>
#endif
int ok = 1;
",
            ),
            ("real_cstdint.cpp", "#include <cstdint>\nint x = 0;\n"),
        ],
    );

    for compat_flag in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope_flag in ["-fkiln-pp-record=full", "-fkiln-pp-record=structure"] {
            let p = ok(
                &d,
                &[
                    compat_flag,
                    scope_flag,
                    "-fkiln-pp-record-resolve-skipped",
                    "-fkiln-pch-snapshot=write",
                    "-v",
                    "-x",
                    "c++-header",
                    "pre.h",
                    "-o",
                    "pre.pch",
                ],
            );
            assert!(p.stderr.contains("snapshot written"), "{}", p.stderr);
            let snap = ok(
                &d,
                &[
                    compat_flag,
                    "-include-pch",
                    "pre.pch",
                    "-fkiln-pch-snapshot=load",
                    "-v",
                    scope_flag,
                    "-fkiln-pp-record-resolve-skipped",
                    "-fkiln-dump-pp-record",
                    "-fsyntax-only",
                    "main.cpp",
                ],
            );
            assert!(snap.stderr.contains("snapshot matches; restoring it"), "{}", snap.stderr);
            let plain = ok(
                &d,
                &[
                    compat_flag,
                    "-include",
                    "pre.h",
                    scope_flag,
                    "-fkiln-pp-record-resolve-skipped",
                    "-fkiln-dump-pp-record",
                    "-fsyntax-only",
                    "main.cpp",
                ],
            );
            assert_eq!(snap.stdout, plain.stdout, "{compat_flag} {scope_flag}");
            let skipped: Vec<_> =
                snap.stdout.lines().filter(|l| l.starts_with("skipped-inc ")).collect();
            assert_eq!(skipped.len(), 4, "{skipped:?}");
            assert!(
                skipped[0].contains("<stdint-gcc-missing.h>")
                    && skipped[0].contains(" not-found has-include-guard"),
                "{}",
                skipped[0]
            );
            assert!(
                skipped[1].contains("<disj-missing.h>")
                    && skipped[1].contains(" not-found")
                    && !skipped[1].contains("has-include-guard"),
                "{}",
                skipped[1]
            );
            assert!(
                skipped[2].contains("<tail-guarded.h>")
                    && skipped[2].contains(" not-found has-include-guard"),
                "{}",
                skipped[2]
            );
            assert!(
                skipped[3].contains("<tail-negated.h>")
                    && skipped[3].contains(" not-found")
                    && !skipped[3].contains("has-include-guard"),
                "{}",
                skipped[3]
            );
        }

        // Real GCC 14 `<cstdint>` test when libstdc++ 14 headers are installed.
        if Path::new("/usr/include/c++/14/cstdint").exists() {
            let out = ok(
                &d,
                &[
                    compat_flag,
                    "-fkiln-pp-record=structure",
                    "-fkiln-pp-record-resolve-skipped",
                    "-fkiln-dump-pp-record",
                    "-fsyntax-only",
                    "real_cstdint.cpp",
                ],
            );
            let stdint_gcc: Vec<_> = out
                .stdout
                .lines()
                .filter(|l| l.starts_with("skipped-inc ") && l.contains("<stdint-gcc.h>"))
                .collect();
            assert!(
                !stdint_gcc.is_empty(),
                "expected skipped-inc for <stdint-gcc.h> in <cstdint> ({compat_flag}):\n{}",
                out.stdout
            );
            for line in stdint_gcc {
                assert!(
                    line.contains(" not-found has-include-guard"),
                    "expected settled missing guard for <stdint-gcc.h> ({compat_flag}): {line}"
                );
            }
        }
    }
}

/// WP-5182: PCH snapshot carries packed local + ambient conditional provenance
/// (`CondProv`) with byte-identical `-fkiln-dump-pp-record` output vs plain
/// `-include` across compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5182_pch_snapshot_carries_local_and_ambient_cond_provenance() {
    let d = tree(
        "wp5182-pch-local-prov",
        &[
            (
                "dep.h",
                "\
#ifndef LOCAL
#define ENABLE 1
#endif
#ifdef ENABLE
#include \"owned.h\"
#endif
#if 0
#define ENABLE0 1
#endif
#ifdef ENABLE0
#include \"owned.h\"
#endif
",
            ),
            ("owned.h", "int owned_v;\n"),
            (
                "pre.h",
                "\
#ifndef PRE_H
#define PRE_H
#ifdef _GNU_SOURCE
#include \"dep.h\"
#endif
#endif
",
            ),
            (
                "main.cpp",
                "\
#ifdef ENABLE
#include \"owned.h\"
#endif
#ifdef PRE_H
int ok = 1;
#endif
",
            ),
        ],
    );

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let pch = format!("pre-{}.pch", if compat.ends_with("19") { "19" } else { "22" });
        let p = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-DLOCAL",
                "-fkiln-pp-record",
                "-fkiln-pch-snapshot=write",
                "-v",
                "-x",
                "c++-header",
                "pre.h",
                "-o",
                &pch,
            ],
        );
        assert!(p.stderr.contains("snapshot written"), "{compat}: {}", p.stderr);

        let snap = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-DLOCAL",
                "-include-pch",
                &pch,
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main.cpp",
            ],
        );
        assert!(
            snap.stderr.contains("snapshot matches; restoring it"),
            "{compat}: {}",
            snap.stderr
        );

        let plain = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-DLOCAL",
                "-include",
                "pre.h",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main.cpp",
            ],
        );
        assert_eq!(snap.stdout, plain.stdout, "{compat}");
        // Inside `pre.h` (forced-include ambient CMDLINE): `#ifndef PRE_H` has `local-prov none`,
        // `#ifdef _GNU_SOURCE` has `local-prov predefine`.
        assert!(
            snap.stdout.contains("ifndef taken guard prov cmdline local-prov none"),
            "{compat}:\n{}",
            snap.stdout
        );
        assert!(
            snap.stdout.contains("ifdef taken prov cmdline,predefine local-prov predefine"),
            "{compat}:\n{}",
            snap.stdout
        );
        // Inside `dep.h` (ambient ALL from forced-include + `_GNU_SOURCE`):
        // `#ifdef ENABLE` has `local-prov cmdline`, `#ifdef ENABLE0` has `local-prov none`.
        assert!(
            snap.stdout.contains("ifdef not-taken prov cmdline,predefine local-prov cmdline"),
            "{compat}:\n{}",
            snap.stdout
        );
        assert!(
            snap.stdout.contains("ifdef not-taken prov cmdline,predefine local-prov none"),
            "{compat}:\n{}",
            snap.stdout
        );
    }
}

/// WP-5181: PCH snapshots built with `-fkiln-pp-record-resolve-skipped` carry
/// `probe_skipped` lookups in the snapshot's `LookupLog` (at both compat 19
/// and compat 22):
/// - Unrelated `-I` dirs or unrelated files still restore the snapshot.
/// - An added `-I` dir that resolves a previously missing skipped `#include`
///   or shadows a previously resolved skipped `#include_next` refuses the
///   snapshot and re-resolves on replay.
/// - Creating or removing an absolute skipped target refuses the snapshot even
///   with the same search list (`check_absolute`).
/// - Unopened skipped targets stay out of `-M` dependencies.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5181_pch_snapshot_carries_probe_skipped_lookups() {
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let d = scratch::scratch(&format!("wp5181-pch-{compat}"));
        for sub in ["d1", "d2", "extra", "add", "shadow", "abs"] {
            std::fs::create_dir_all(d.join(sub)).unwrap();
        }
        let abs_target = d.join("abs/abs_skipped.h");
        let abs_str = abs_target.to_string_lossy().into_owned();
        std::fs::write(
            d.join("d1/chain.h"),
            "#if 0\n#include_next \"chain.h\"\n#endif\ninline int chain_val() { return 7; }\n",
        )
        .unwrap();
        std::fs::write(d.join("d2/chain.h"), "#error MUST_NOT_OPEN_D2_CHAIN\n").unwrap();
        std::fs::write(d.join("only_skipped.h"), "#error MUST_NOT_OPEN_ONLY\n").unwrap();
        std::fs::write(d.join("extra/unrelated.h"), "int u;\n").unwrap();
        std::fs::write(d.join("add/opt_skipped.h"), "#error MUST_NOT_OPEN_OPT\n").unwrap();
        std::fs::write(d.join("shadow/chain.h"), "#error MUST_NOT_OPEN_SHADOW\n").unwrap();
        std::fs::write(
            d.join("pre.h"),
            format!(
                "\
#ifndef PRE_H
#define PRE_H
#include \"chain.h\"
#if 0
#include \"only_skipped.h\"
#include <opt_skipped.h>
#include \"{abs_str}\"
#endif
#endif
"
            ),
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "int main() { return chain_val(); }\n").unwrap();

        // Build PCH snapshot with `-fkiln-pp-record-resolve-skipped`.
        let p = ok(
            &d,
            &[
                compat,
                "-std=c++20",
                "-I",
                "d1",
                "-I",
                "d2",
                "-fkiln-pp-record-resolve-skipped",
                "-fkiln-pch-snapshot=write",
                "-v",
                "-x",
                "c++-header",
                "pre.h",
                "-o",
                "pre.pch",
            ],
        );
        assert!(p.stderr.contains("snapshot written"), "{compat}: {}", p.stderr);

        // 1. `-M` dependency output never lists any unopened skipped target.
        let deps = ok(
            &d,
            &[
                compat,
                "-std=c++20",
                "-I",
                "d1",
                "-I",
                "d2",
                "-M",
                "-include",
                "pre.h",
                "-fkiln-pp-record-resolve-skipped",
                "t.cpp",
            ],
        );
        for unopened in ["only_skipped.h", "d2/chain.h", "opt_skipped.h", "abs_skipped.h"] {
            assert!(
                !deps.stdout.contains(unopened),
                "{compat}: {unopened} in -M:\n{}",
                deps.stdout
            );
        }

        // 2. Consumer with an unrelated `-I extra` (holding `unrelated.h`) restores
        //    the snapshot and carries the resolved skipped rows.
        let restore_extra = ok(
            &d,
            &[
                compat,
                "-std=c++20",
                "-I",
                "extra",
                "-I",
                "d1",
                "-I",
                "d2",
                "-include-pch",
                "pre.pch",
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-pp-record-resolve-skipped",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "t.cpp",
            ],
        );
        assert!(
            restore_extra.stderr.contains("snapshot matches; restoring it"),
            "{compat}: {}",
            restore_extra.stderr
        );
        assert!(
            restore_extra.stdout.contains("include_next \"chain.h\" header-name")
                && restore_extra.stdout.contains(" file chain.h "),
            "{compat}: {}",
            restore_extra.stdout
        );
        assert!(
            restore_extra.stdout.contains("include <opt_skipped.h> header-name")
                && restore_extra.stdout.contains(" not-found "),
            "{compat}: {}",
            restore_extra.stdout
        );

        // 3. Consumer adding `-I add` (which supplies previously missing `<opt_skipped.h>`)
        //    refuses the snapshot via the carried `LookupLog` and replays accurately.
        let add_opt = ok(
            &d,
            &[
                compat,
                "-std=c++20",
                "-I",
                "d1",
                "-I",
                "d2",
                "-I",
                "add",
                "-include-pch",
                "pre.pch",
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-pp-record-resolve-skipped",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "t.cpp",
            ],
        );
        assert!(
            !add_opt.stderr.contains("snapshot matches; restoring it")
                && add_opt.stderr.contains("add/opt_skipped.h"),
            "{compat}: expected refusal for add/opt_skipped.h:\n{}",
            add_opt.stderr
        );
        assert!(
            add_opt.stdout.contains("include <opt_skipped.h> header-name")
                && add_opt.stdout.contains(" file opt_skipped.h "),
            "{compat}: {}",
            add_opt.stdout
        );

        // 4. Consumer inserting `-I shadow` between `d1` and `d2` (shadowing skipped
        //    `#include_next "chain.h"`) refuses the snapshot and resolves to `shadow/chain.h`.
        let shadow_next = ok(
            &d,
            &[
                compat,
                "-std=c++20",
                "-I",
                "d1",
                "-I",
                "shadow",
                "-I",
                "d2",
                "-include-pch",
                "pre.pch",
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-pp-record-resolve-skipped",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "t.cpp",
            ],
        );
        assert!(
            !shadow_next.stderr.contains("snapshot matches; restoring it")
                && shadow_next.stderr.contains("shadow/chain.h"),
            "{compat}: expected refusal for shadowed #include_next:\n{}",
            shadow_next.stderr
        );
        assert!(
            shadow_next.stdout.contains("include_next \"chain.h\" header-name")
                && shadow_next.stdout.contains(" file chain.h "),
            "{compat}: {}",
            shadow_next.stdout
        );

        // 5. Creating the absolute skipped target refuses even on the SAME search list
        //    (`check_absolute`), and removing it restores again!
        std::fs::write(&abs_target, "#error MUST_NOT_OPEN_ABS\n").unwrap();
        let abs_appear = ok(
            &d,
            &[
                compat,
                "-std=c++20",
                "-I",
                "d1",
                "-I",
                "d2",
                "-include-pch",
                "pre.pch",
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-pp-record-resolve-skipped",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "t.cpp",
            ],
        );
        assert!(
            !abs_appear.stderr.contains("snapshot matches; restoring it")
                && abs_appear.stderr.contains(&abs_str),
            "{compat}: expected check_absolute refusal:\n{}",
            abs_appear.stderr
        );
        assert!(
            abs_appear.stdout.contains(" file abs_skipped.h "),
            "{compat}: {}",
            abs_appear.stdout
        );
        std::fs::remove_file(&abs_target).unwrap();
        let abs_gone = ok(
            &d,
            &[
                compat,
                "-std=c++20",
                "-I",
                "d1",
                "-I",
                "d2",
                "-include-pch",
                "pre.pch",
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-pp-record-resolve-skipped",
                "-fsyntax-only",
                "t.cpp",
            ],
        );
        assert!(
            abs_gone.stderr.contains("snapshot matches; restoring it"),
            "{compat}: {}",
            abs_gone.stderr
        );
    }
}

/// WP-5217: PCH snapshot restore and header replay preserve `prefix_main_files`
/// and query-time configuration-scope placement decisions identically across
/// `-fclang-compat=19` and `-fclang-compat=22` in both `Full` and `Structure`
/// record scopes.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5217_pch_snapshot_and_replay_carry_scope_neutrality() {
    let d = tree(
        "wp5217-pch-scope-neutrality",
        &[
            (
                "pre.h",
                "\
#ifndef PRE_H
#define PRE_H
namespace pre_ns {
  void keep1();
#ifndef ALT
  void keep2();
#else
  void keep2_alt();
  namespace shifted {
#endif
  void other();
#ifdef ALT
  }
#endif
}
#ifdef ALT
#define PCH_OPEN_NS namespace from_pch {
#endif
#endif
",
            ),
            (
                "pre_macro.h",
                "\
#ifndef PRE_MACRO_H
#define PRE_MACRO_H
#ifdef ALT
#define PCH_BEGIN namespace from_pch {
#define PCH_END }
#else
#define PCH_BEGIN
#define PCH_END
#endif
#endif
",
            ),
            (
                "pre_paste.h",
                "\
#ifndef PRE_PASTE_H
#define PRE_PASTE_H
#define CAT2(a, b) a##b
#define CAT(a, b) CAT2(a, b)
#ifdef ALT
#define BEGIN_1 namespace from_pch {
#define END_1 }
#else
#define BEGIN_1
#define END_1
#endif
namespace pre_wrap {
  CAT(BEGIN_, 1)
  void pre_inner();
  CAT(END_, 1)
}
#endif
",
            ),
            (
                "main_macro.cpp",
                "\
namespace consumer {
  void before_macro();
  PCH_BEGIN
  void after_macro();
  PCH_END
}
",
            ),
            (
                "main_paste.cpp",
                "\
namespace consumer {
  void before_paste();
  CAT(BEGIN_, 1)
  void after_paste();
  CAT(END_, 1)
}
",
            ),
            (
                "main.cpp",
                "\
namespace consumer {
  void before_cond();
#ifdef ALT
  PCH_OPEN_NS
#endif
  void after_cond();
#ifdef ALT
  }
#endif
}
",
            ),
        ],
    );

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (prod_flag, cons_flag) in [
            ("-fkiln-pp-record", "-fkiln-dump-pp-record"),
            ("-fkiln-pp-record=structure", "-fkiln-pp-record=structure"),
        ] {
            let pch = format!(
                "pre-{}-{}.pch",
                if compat.ends_with("19") { "19" } else { "22" },
                if prod_flag.contains("structure") { "struct" } else { "full" }
            );
            let p = ok(
                &d,
                &[
                    "-std=c++20",
                    compat,
                    prod_flag,
                    "-fkiln-pch-snapshot=write",
                    "-v",
                    "-x",
                    "c++-header",
                    "pre.h",
                    "-o",
                    &pch,
                ],
            );
            assert!(p.stderr.contains("snapshot written"), "{compat} {prod_flag}: {}", p.stderr);

            let snap = ok(
                &d,
                &[
                    "-std=c++20",
                    compat,
                    "-include-pch",
                    &pch,
                    "-fkiln-pch-snapshot=load",
                    "-v",
                    cons_flag,
                    "-fkiln-dump-pp-record",
                    "-fsyntax-only",
                    "main.cpp",
                ],
            );
            assert!(
                snap.stderr.contains("snapshot matches; restoring it"),
                "{compat} {prod_flag}: {}",
                snap.stderr
            );

            let replay = ok(
                &d,
                &[
                    "-std=c++20",
                    compat,
                    "-include-pch",
                    &pch,
                    "-fno-kiln-pch-snapshot",
                    cons_flag,
                    "-fkiln-dump-pp-record",
                    "-fsyntax-only",
                    "main.cpp",
                ],
            );

            let plain = ok(
                &d,
                &[
                    "-std=c++20",
                    compat,
                    "-include",
                    "pre.h",
                    cons_flag,
                    "-fkiln-dump-pp-record",
                    "-fsyntax-only",
                    "main.cpp",
                ],
            );

            assert_eq!(snap.stdout, plain.stdout, "{compat} {prod_flag} snap vs plain");
            assert_eq!(replay.stdout, plain.stdout, "{compat} {prod_flag} replay vs plain");
        }

        // Verify PCH snapshot & replay carry `pre_macro.h` and `pre_paste.h`
        // identically, and verify `FrontEnd::placement_admissible` enforces:
        //  - `pre.h` (non-neutral prefix chain): refuses even before `main.cpp`'s conds.
        //  - `pre_macro.h` (macro-only prefix): certifies before `PCH_BEGIN`, refuses after.
        //  - `pre_paste.h` (user `##`-pasted macro in PCH prefix): carries `prefix_main_files`
        //    across snapshot restore so query-time Rule P refuses `CAT(BEGIN_, 1)`.
        let pch_m = format!("pre-macro-{}.pch", if compat.ends_with("19") { "19" } else { "22" });
        let pm = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-fkiln-pp-record=structure",
                "-fkiln-decl-extents",
                "-fkiln-pch-snapshot=write",
                "-v",
                "-x",
                "c++-header",
                "pre_macro.h",
                "-o",
                &pch_m,
            ],
        );
        assert!(pm.stderr.contains("snapshot written"), "{compat} macro pch: {}", pm.stderr);
        let snap_m = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-include-pch",
                &pch_m,
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-pp-record=structure",
                "-fkiln-decl-extents",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main_macro.cpp",
            ],
        );
        assert!(
            snap_m.stderr.contains("snapshot matches; restoring it"),
            "{compat} macro snap: {}",
            snap_m.stderr
        );
        let replay_m = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-include-pch",
                &pch_m,
                "-fno-kiln-pch-snapshot",
                "-fkiln-pp-record=structure",
                "-fkiln-decl-extents",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main_macro.cpp",
            ],
        );
        let plain_m = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-include",
                "pre_macro.h",
                "-fkiln-pp-record=structure",
                "-fkiln-decl-extents",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main_macro.cpp",
            ],
        );
        assert_eq!(snap_m.stdout, plain_m.stdout, "{compat} macro snap vs plain");
        assert_eq!(replay_m.stdout, plain_m.stdout, "{compat} macro replay vs plain");

        let pch_p = format!("pre-paste-{}.pch", if compat.ends_with("19") { "19" } else { "22" });
        let pp_out = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-fkiln-pp-record=structure",
                "-fkiln-decl-extents",
                "-fkiln-pch-snapshot=write",
                "-v",
                "-x",
                "c++-header",
                "pre_paste.h",
                "-o",
                &pch_p,
            ],
        );
        assert!(
            pp_out.stderr.contains("snapshot written"),
            "{compat} paste pch: {}",
            pp_out.stderr
        );

        let snap_p = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-include-pch",
                &pch_p,
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-pp-record=structure",
                "-fkiln-decl-extents",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main_paste.cpp",
            ],
        );
        assert!(
            snap_p.stderr.contains("snapshot matches; restoring it"),
            "{compat} paste snap: {}",
            snap_p.stderr
        );
        let replay_p = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-include-pch",
                &pch_p,
                "-fno-kiln-pch-snapshot",
                "-fkiln-pp-record=structure",
                "-fkiln-decl-extents",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main_paste.cpp",
            ],
        );
        let plain_p = ok(
            &d,
            &[
                "-std=c++20",
                compat,
                "-include",
                "pre_paste.h",
                "-fkiln-pp-record=structure",
                "-fkiln-decl-extents",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main_paste.cpp",
            ],
        );
        assert_eq!(snap_p.stdout, plain_p.stdout, "{compat} paste snap vs plain");
        assert_eq!(replay_p.stdout, plain_p.stdout, "{compat} paste replay vs plain");

        let main_src = std::fs::read_to_string(d.join("main.cpp")).unwrap();
        let before_off = u32::try_from(main_src.find("void before_cond();").unwrap()).unwrap();
        let mut opts = kiln_driver::front_end::FrontEndOptions::default();
        opts.working_directory = Some(d.to_path_buf());
        opts.pp_record = true;
        opts.pp_record_scope = kiln_pp::PpRecordScope::Structure;
        opts.decl_extents = true;
        let argv: Vec<String> =
            ["-std=c++20", compat, "-include", "pre.h", "-fsyntax-only", "main.cpp"]
                .into_iter()
                .map(str::to_owned)
                .collect();
        let res = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
            let main = fe.main_file.unwrap();
            let adm = fe.placement_admissible(main, before_off);
            let rep = fe.placement_hazards(main, before_off, &kiln_driver::PlacementOptions::off());
            assert_eq!(rep.verdict.as_ref().map(|e| e.placement).map_err(|&r| r), adm);
            if let Err(r) = adm {
                assert_eq!(rep.blocking_hazards().next().unwrap().reason, r);
            }
            adm
        })
        .unwrap();
        assert_eq!(res.errors, 0, "{compat}");
        assert_eq!(res.driver_errors, 0, "{compat}");
        assert!(
            matches!(
                res.value.unwrap(),
                Err(kiln_driver::PlacementReason::ConditionalArmChangesScope { .. })
            ),
            "{compat}: pre.h non-neutral chain must refuse even before_cond"
        );

        let macro_src = std::fs::read_to_string(d.join("main_macro.cpp")).unwrap();
        let before_m = u32::try_from(macro_src.find("void before_macro();").unwrap()).unwrap();
        let after_m = u32::try_from(macro_src.find("void after_macro();").unwrap()).unwrap();
        let mut opts_m = kiln_driver::front_end::FrontEndOptions::default();
        opts_m.working_directory = Some(d.to_path_buf());
        opts_m.pp_record = true;
        opts_m.pp_record_scope = kiln_pp::PpRecordScope::Structure;
        opts_m.decl_extents = true;
        let argv_m: Vec<String> =
            ["-std=c++20", compat, "-include", "pre_macro.h", "-fsyntax-only", "main_macro.cpp"]
                .into_iter()
                .map(str::to_owned)
                .collect();
        let res_m = kiln_driver::front_end::run_front_end("kiln++", &argv_m, opts_m, |fe| {
            let main = fe.main_file.unwrap();
            let off_opts = kiln_driver::PlacementOptions::off();
            let b = fe.placement_admissible(main, before_m);
            let b_rep = fe.placement_hazards(main, before_m, &off_opts);
            assert_eq!(b_rep.verdict.as_ref().map(|e| e.placement).map_err(|&r| r), b);
            let a = fe.placement_admissible(main, after_m);
            let a_rep = fe.placement_hazards(main, after_m, &off_opts);
            assert_eq!(a_rep.verdict.as_ref().map(|e| e.placement).map_err(|&r| r), a);
            if let Err(r) = a {
                assert_eq!(a_rep.blocking_hazards().next().unwrap().reason, r);
            }
            (b, a)
        })
        .unwrap();
        assert_eq!(res_m.errors, 0, "{compat} macro");
        assert_eq!(res_m.driver_errors, 0, "{compat} macro");
        let (before_res, after_res) = res_m.value.unwrap();
        assert!(before_res.is_ok(), "{compat}: before_macro should certify: {before_res:?}");
        assert!(
            matches!(
                after_res,
                Err(kiln_driver::PlacementReason::ConditionalArmChangesScope { .. })
            ),
            "{compat}: after_macro must refuse via PCH_BEGIN hazard: {after_res:?}"
        );

        let paste_src = std::fs::read_to_string(d.join("main_paste.cpp")).unwrap();
        let before_p = u32::try_from(paste_src.find("void before_paste();").unwrap()).unwrap();
        let after_p = u32::try_from(paste_src.find("void after_paste();").unwrap()).unwrap();
        let mut opts_p = kiln_driver::front_end::FrontEndOptions::default();
        opts_p.working_directory = Some(d.to_path_buf());
        opts_p.pp_record = true;
        opts_p.pp_record_scope = kiln_pp::PpRecordScope::Structure;
        opts_p.decl_extents = true;
        let argv_p: Vec<String> =
            ["-std=c++20", compat, "-include", "pre_paste.h", "-fsyntax-only", "main_paste.cpp"]
                .into_iter()
                .map(str::to_owned)
                .collect();
        let res_p = kiln_driver::front_end::run_front_end("kiln++", &argv_p, opts_p, |fe| {
            let main = fe.main_file.unwrap();
            let off_opts = kiln_driver::PlacementOptions::off();
            let b = fe.placement_admissible(main, before_p);
            let b_rep = fe.placement_hazards(main, before_p, &off_opts);
            assert_eq!(b_rep.verdict.as_ref().map(|e| e.placement).map_err(|&r| r), b);
            if let Err(r) = b {
                assert_eq!(b_rep.blocking_hazards().next().unwrap().reason, r);
            }
            let a = fe.placement_admissible(main, after_p);
            let a_rep = fe.placement_hazards(main, after_p, &off_opts);
            assert_eq!(a_rep.verdict.as_ref().map(|e| e.placement).map_err(|&r| r), a);
            if let Err(r) = a {
                assert_eq!(a_rep.blocking_hazards().next().unwrap().reason, r);
            }
            (b, a)
        })
        .unwrap();
        assert_eq!(res_p.errors, 0, "{compat} paste");
        assert_eq!(res_p.driver_errors, 0, "{compat} paste");
        let (before_res, after_res) = res_p.value.unwrap();
        assert!(
            matches!(
                before_res,
                Err(kiln_driver::PlacementReason::ConditionalArmChangesScope { .. }
                    | kiln_driver::PlacementReason::UnknownText)
            ),
            "{compat}: pre_paste.h itself uses CAT(BEGIN_, 1), so before_paste refuses: {before_res:?}"
        );
        assert!(
            matches!(
                after_res,
                Err(kiln_driver::PlacementReason::ConditionalArmChangesScope { .. }
                    | kiln_driver::PlacementReason::UnknownText)
            ),
            "{compat}: after_paste must refuse: {after_res:?}"
        );
    }
}

/// WP-5196: PCH snapshot restore re-checks skipped-group probes (`stat`-only,
/// without trusting producer misses) on both the same search list and a
/// different search list (at both compat 19 and compat 22):
/// - (A) Same search list (`-I d1 -I d2`): creating `d2/opt_skipped.h` after
///   PCH write refuses the snapshot and replays to match a fresh run.
/// - (B) Different search list (`-I extra -I d1 -I d2`): creating
///   `d2/opt_skipped.h` in producer-searched `d2` also refuses and replays to
///   match a fresh run.
/// - Creating an unrelated file (`d2/unrelated.h`) still restores cleanly.
/// - Creating a file for a live `__has_include(<live_miss.h>)` miss in `d2`
///   leaves live-lookup trust unchanged (still restores).
/// - Shadowing (`d1/found_skipped.h`) or removing (`d2/found_skipped.h`) an
///   unopened skipped hit refuses and replays on both search lists.
/// - Creating a skipped `#embed <res_skipped.bin>` target in a producer
///   `--embed-dir` (`e2`) refuses and replays on both search lists.
/// - Unopened skipped targets are never opened (`#error` stays silent) and
///   never appear in `-M` dependency output.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5196_pch_snapshot_rechecks_skipped_probes_in_producer_dirs() {
    let skipped_lines = |out: &Out| -> Vec<String> {
        out.stdout
            .lines()
            .filter(|l| l.starts_with("skipped-inc "))
            .map(ToOwned::to_owned)
            .collect()
    };

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let d = scratch::scratch(&format!("wp5196-pch-{compat}"));
        for sub in ["d1", "d2", "extra", "e1", "e2"] {
            std::fs::create_dir_all(d.join(sub)).unwrap();
        }
        std::fs::write(d.join("d2/found_skipped.h"), "#error MUST_NOT_OPEN_FOUND\n").unwrap();
        std::fs::write(
            d.join("pre.h"),
            "\
#ifndef PRE_H
#define PRE_H
int pre_v = 1;
#if __has_include(<live_miss.h>)
#define HAS_LIVE 1
#else
#define HAS_LIVE 0
#endif
#if 0
#include <opt_skipped.h>
#include <found_skipped.h>
#embed <res_skipped.bin>
#endif
#endif
",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "int main() { return pre_v + HAS_LIVE; }\n").unwrap();

        let p = ok(
            &d,
            &[
                compat,
                "-std=c++20",
                "-I",
                "d1",
                "-I",
                "d2",
                "--embed-dir=e1",
                "--embed-dir=e2",
                "-fkiln-pp-record-resolve-skipped",
                "-fkiln-pch-snapshot=write",
                "-v",
                "-x",
                "c++-header",
                "pre.h",
                "-o",
                "pre.pch",
            ],
        );
        assert!(p.stderr.contains("snapshot written"), "{compat}: {}", p.stderr);

        let load = |extra: bool| -> Out {
            let mut args = vec![compat, "-std=c++20"];
            if extra {
                args.extend(["-I", "extra"]);
            }
            args.extend([
                "-I",
                "d1",
                "-I",
                "d2",
                "--embed-dir=e1",
                "--embed-dir=e2",
                "-include-pch",
                "pre.pch",
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-pp-record-resolve-skipped",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "t.cpp",
            ]);
            ok(&d, &args)
        };
        let fresh = |extra: bool| -> Out {
            let mut args = vec![compat, "-std=c++20"];
            if extra {
                args.extend(["-I", "extra"]);
            }
            args.extend([
                "-I",
                "d1",
                "-I",
                "d2",
                "--embed-dir=e1",
                "--embed-dir=e2",
                "-include",
                "pre.h",
                "-fkiln-pp-record-resolve-skipped",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "t.cpp",
            ]);
            ok(&d, &args)
        };

        // 1. Baseline & unrelated file in `d2`: both search lists restore cleanly.
        for extra in [false, true] {
            let out = load(extra);
            assert!(
                out.stderr.contains("snapshot matches; restoring it"),
                "{compat} extra={extra}: {}",
                out.stderr
            );
            assert_eq!(skipped_lines(&out), skipped_lines(&fresh(extra)));
        }
        std::fs::write(d.join("d2/unrelated.h"), "int u;\n").unwrap();
        for extra in [false, true] {
            let out = load(extra);
            assert!(
                out.stderr.contains("snapshot matches; restoring it"),
                "{compat} unrelated extra={extra}: {}",
                out.stderr
            );
        }
        std::fs::remove_file(d.join("d2/unrelated.h")).unwrap();

        // 2. Live `__has_include(<live_miss.h>)` miss created in `d2`: live trust
        //    stays unchanged (both search lists still restore).
        std::fs::write(d.join("d2/live_miss.h"), "int live_m;\n").unwrap();
        for extra in [false, true] {
            let out = load(extra);
            assert!(
                out.stderr.contains("snapshot matches; restoring it"),
                "{compat} live_miss extra={extra}: {}",
                out.stderr
            );
        }
        std::fs::remove_file(d.join("d2/live_miss.h")).unwrap();

        // 3. Repro (A) & (B): create `d2/opt_skipped.h` in producer-searched `d2` ->
        //    both same search list and `-I extra -I d1 -I d2` refuse and replay to
        //    match a fresh run (`file opt_skipped.h`), without opening it!
        std::fs::write(d.join("d2/opt_skipped.h"), "#error MUST_NOT_OPEN_OPT\n").unwrap();
        for extra in [false, true] {
            let out = load(extra);
            let f = fresh(extra);
            assert!(
                !out.stderr.contains("snapshot matches; restoring it")
                    && out.stderr.contains("d2/opt_skipped.h"),
                "{compat} opt_skipped extra={extra}: {}",
                out.stderr
            );
            assert!(
                out.stdout.contains("include <opt_skipped.h> header-name")
                    && out.stdout.contains(" file opt_skipped.h "),
                "{compat} opt_skipped extra={extra}: {}",
                out.stdout
            );
            assert_eq!(skipped_lines(&out), skipped_lines(&f));
        }

        // `-M` never lists any unopened skipped target.
        let deps = ok(
            &d,
            &[
                compat,
                "-std=c++20",
                "-I",
                "d1",
                "-I",
                "d2",
                "--embed-dir=e1",
                "--embed-dir=e2",
                "-M",
                "-include",
                "pre.h",
                "-fkiln-pp-record-resolve-skipped",
                "t.cpp",
            ],
        );
        for unopened in ["opt_skipped.h", "found_skipped.h", "res_skipped.bin"] {
            assert!(
                !deps.stdout.contains(unopened),
                "{compat}: {unopened} leaked into -M:\n{}",
                deps.stdout
            );
        }
        std::fs::remove_file(d.join("d2/opt_skipped.h")).unwrap();

        // 4. Shadowing unopened skipped hit `d2/found_skipped.h` via `d1/found_skipped.h`:
        //    both search lists refuse and replay.
        std::fs::write(d.join("d1/found_skipped.h"), "#error MUST_NOT_OPEN_SHADOW\n").unwrap();
        for extra in [false, true] {
            let out = load(extra);
            assert!(
                !out.stderr.contains("snapshot matches; restoring it")
                    && out.stderr.contains("d1/found_skipped.h"),
                "{compat} shadow found_skipped extra={extra}: {}",
                out.stderr
            );
            assert_eq!(skipped_lines(&out), skipped_lines(&fresh(extra)));
        }
        std::fs::remove_file(d.join("d1/found_skipped.h")).unwrap();

        // 5. Removing unopened skipped hit `d2/found_skipped.h`:
        //    both search lists refuse and replay as `not-found`.
        std::fs::remove_file(d.join("d2/found_skipped.h")).unwrap();
        for extra in [false, true] {
            let out = load(extra);
            let f = fresh(extra);
            assert!(
                !out.stderr.contains("snapshot matches; restoring it")
                    && out.stderr.contains("d2/found_skipped.h"),
                "{compat} remove found_skipped extra={extra}: {}",
                out.stderr
            );
            assert!(
                out.stdout.contains("include <found_skipped.h> header-name")
                    && out.stdout.contains(" not-found "),
                "{compat} remove found_skipped extra={extra}: {}",
                out.stdout
            );
            assert_eq!(skipped_lines(&out), skipped_lines(&f));
        }
        std::fs::write(d.join("d2/found_skipped.h"), "#error MUST_NOT_OPEN_FOUND\n").unwrap();

        // 6. Skipped `#embed <res_skipped.bin>` appearing in producer `--embed-dir=e2`:
        //    both search lists refuse and replay to match a fresh run.
        std::fs::write(d.join("e2/res_skipped.bin"), "BYTES").unwrap();
        for extra in [false, true] {
            let out = load(extra);
            let f = fresh(extra);
            assert!(
                !out.stderr.contains("snapshot matches; restoring it")
                    && out.stderr.contains("e2/res_skipped.bin"),
                "{compat} embed extra={extra}: {}",
                out.stderr
            );
            assert!(
                out.stdout.contains("embed <res_skipped.bin> header-name")
                    && out.stdout.contains(" file res_skipped.bin "),
                "{compat} embed extra={extra}: {}",
                out.stdout
            );
            assert_eq!(skipped_lines(&out), skipped_lines(&f));
        }
        std::fs::remove_file(d.join("e2/res_skipped.bin")).unwrap();

        // 7. Back to original filesystem state: both search lists restore again.
        for extra in [false, true] {
            let out = load(extra);
            assert!(
                out.stderr.contains("snapshot matches; restoring it"),
                "{compat} restored-again extra={extra}: {}",
                out.stderr
            );
        }
    }
}

/// WP-5496 (10) & (9): `PpRecord::invalid_paste_row` through a restored PCH
/// snapshot whose prefix holds the macro and whose main file makes the failing
/// call, plus C mode and `-fclang-compat=19` / `22` diagnostic parity.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers PCH snapshot restore, C++ mode, and C mode at both compat levels"
)]
fn invalid_paste_row_across_pch_snapshot_and_compat_modes() {
    use kiln_diag::DiagId;
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};
    use kiln_pp::{MadeKind, Origin};

    let d = tree(
        "wp5496-pch-invalid-paste",
        &[
            (
                "prefix.h",
                "#define DROP(...)\n\
                 #define USE(x) DROP(prefix_ ## x) x\n",
            ),
            (
                "main.cpp",
                "namespace n { struct X {}; }\n\
                 using T = USE(::n::X);\n",
            ),
            (
                "standalone.cpp",
                "#define DROP(...)\n\
                 #define USE(x) DROP(prefix_ ## x) x\n\
                 namespace n { struct X {}; }\n\
                 using T = USE(::n::X);\n",
            ),
            (
                "main.c",
                "#define DROP(...)\n\
                 #define USE(x) DROP(prefix_ ## x) x\n\
                 int USE(+);\n",
            ),
        ],
    );

    for compat in ["19", "22"] {
        let pch_name = format!("prefix-c{compat}.pch");
        // Build a PCH snapshot carrying the full preprocessing record at this compat level.
        ok(
            d.as_path(),
            &[
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                &format!("-fclang-compat={compat}"),
                "-x",
                "c++-header",
                "-fkiln-pch-snapshot=write",
                "-fkiln-pp-record",
                "prefix.h",
                "-o",
                &pch_name,
            ],
        );

        let via_pch = run(
            d.as_path(),
            &[
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                &format!("-fclang-compat={compat}"),
                "-include-pch",
                &pch_name,
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main.cpp",
            ],
        );
        assert_ne!(via_pch.code, 0, "compat={compat}: expected invalid-paste error");
        assert!(
            via_pch.stderr.contains("snapshot matches; restoring it"),
            "compat={compat}: {}",
            via_pch.stderr
        );
        assert!(
            via_pch.stderr.contains("pasting formed 'prefix_::', an invalid preprocessing token"),
            "compat={compat}: {}",
            via_pch.stderr
        );
        let via_inc = run(
            d.as_path(),
            &[
                "-std=c++20",
                "--target=aarch64-unknown-linux-gnu",
                &format!("-fclang-compat={compat}"),
                "-include",
                "prefix.h",
                "-fkiln-dump-pp-record",
                "-fsyntax-only",
                "main.cpp",
            ],
        );
        assert_eq!(via_pch.stdout, via_inc.stdout, "compat={compat}: PCH vs -include dump");

        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(d.as_path().to_path_buf());
        opts.call_on_cut_short = true;
        let args: Vec<String> = [
            "-std=c++20",
            "--target=aarch64-unknown-linux-gnu",
            &format!("-fclang-compat={compat}"),
            "-fkiln-pp-record",
            "-fsyntax-only",
            "standalone.cpp",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();

        let rep = run_front_end("kiln++", &args, opts, |fe| {
            let rec = fe.pp.record().expect("pp record active after PCH restore");
            let invs: Vec<_> = rec
                .mades()
                .filter(|&b| rec.made(fe.sm, b).is_some_and(|m| m.kind == MadeKind::InvalidPaste))
                .collect();
            assert_eq!(invs.len(), 1, "compat={compat}: expected 1 InvalidPaste");
            let row = rec.invalid_paste_row(fe.sm, invs[0]).expect("paired invalid Paste row");
            assert_eq!(row.kind, MadeKind::Paste);
            assert!(row.invalid);
            assert_eq!(row.operands.len(), 2);
            assert!(matches!(rec.origin(fe.sm, row.operands[0]), Origin::Body { .. }));
            let Origin::Arg { exp, arg: 0, .. } = rec.origin(fe.sm, row.operands[1]) else {
                panic!("compat={compat}: expected right operand Origin::Arg");
            };
            let a = rec.args(exp).next().expect("arg 0");
            let (f, lo) = fe.sm.offset_of(fe.sm.spelling_loc(a.span.lo)).unwrap();
            let (_, hi) = fe.sm.offset_of(fe.sm.spelling_loc(a.span.hi)).unwrap();
            fe.sm.text(f)[lo as usize..hi as usize].to_owned()
        })
        .expect("run_front_end");

        let arg_slice = rep.value.unwrap_or_else(|| {
            panic!("compat={compat}: closure did not run: {:?}", rep.diagnostics)
        });
        assert_eq!(arg_slice, "::n::X", "compat={compat}");
        let pds: Vec<_> = rep
            .diagnostics
            .iter()
            .filter(|diag| diag.id == Some(DiagId::pp_paste_invalid_token))
            .collect();
        assert_eq!(pds.len(), 1, "compat={compat}: diags={:?}", rep.diagnostics);
        assert_eq!(
            pds[0].message, "pasting formed 'prefix_::', an invalid preprocessing token",
            "compat={compat}"
        );

        // C mode at both compat 19 and 22: diagnostic text and operand resolution match.
        let mut copts = FrontEndOptions::default();
        copts.working_directory = Some(d.as_path().to_path_buf());
        copts.call_on_cut_short = true;
        let cargs: Vec<String> = [
            "-std=c11",
            "--target=aarch64-unknown-linux-gnu",
            &format!("-fclang-compat={compat}"),
            "-fkiln-pp-record",
            "-fsyntax-only",
            "main.c",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let crep = run_front_end("kiln", &cargs, copts, |fe| {
            let rec = fe.pp.record().expect("pp record active in C mode");
            let invs: Vec<_> = rec
                .mades()
                .filter(|&b| rec.made(fe.sm, b).is_some_and(|m| m.kind == MadeKind::InvalidPaste))
                .collect();
            assert_eq!(invs.len(), 1, "C compat={compat}");
            let row = rec.invalid_paste_row(fe.sm, invs[0]).expect("C invalid paste row");
            let Origin::Arg { exp, arg: 0, .. } = rec.origin(fe.sm, row.operands[1]) else {
                panic!("C compat={compat}: expected right operand Origin::Arg");
            };
            let a = rec.args(exp).next().unwrap();
            let (f, lo) = fe.sm.offset_of(fe.sm.spelling_loc(a.span.lo)).unwrap();
            let (_, hi) = fe.sm.offset_of(fe.sm.spelling_loc(a.span.hi)).unwrap();
            fe.sm.text(f)[lo as usize..hi as usize].to_owned()
        })
        .expect("C run_front_end");
        assert_eq!(crep.value.as_deref(), Some("+"), "C compat={compat}");
        let cpds: Vec<_> = crep
            .diagnostics
            .iter()
            .filter(|diag| diag.id == Some(DiagId::pp_paste_invalid_token))
            .collect();
        assert_eq!(cpds.len(), 1, "C compat={compat}");
        assert_eq!(
            cpds[0].message, "pasting formed 'prefix_+', an invalid preprocessing token",
            "C compat={compat}"
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp5533_dir_facts_dump_pch_and_existing_dumps_unchanged() {
    let d = tree(
        "wp5533",
        &[
            ("sub.h", "#pragma once\nint sub_v = 1;\n"),
            ("im.h", "#define FROM_IM 7\nint im_discarded = 1;\n"),
            ("hu.h", "#define FROM_HU 3\ninline int hu_v = 2;\n"),
            (
                "prefix.h",
                "#include \"sub.h\"\n#define P_ONE 1\n#if P_ONE || P_UNDEF\n#pragma mark m\n#endif extra\n",
            ),
            (
                "main.cpp",
                "\
#if P_ONE || MISSING
#pragma pack(push, 1)
#pragma pack(pop)
#pragma clang deprecated(P_ONE)
#pragma GCC dependency \"sub.h\"
_Pragma(\"push_macro(\\\"P_ONE\\\") extra\")
_Pragma(\"pop_macro(\\\"P_ONE\\\")\")
int main_v = P_ONE;
#endif extra
",
            ),
            ("im_main.cpp", "int im_v = FROM_IM;\n"),
            (
                "mod.cppm",
                "\
module;
#define ATTR 1
export module m [[ATTR]];
import \"hu.h\" [[ATTR]];
import \"hu.h\"; int after_semi = FROM_HU;
",
            ),
        ],
    );

    // 1. Build a recording PCH (`prefix.h` includes `sub.h` -> 1 carried inclusion).
    ok(
        &d,
        &[
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "prefix.h",
            "-o",
            "prefix.pch",
        ],
    );
    // Restore under `-fsyntax-only` (real snapshot restore: `carried_incs 2` for `prefix.h` + `sub.h`,
    // plus `-E` which also supports `-fkiln-dump-pp-record=dir-facts`).
    for (mode, want_carried) in [("-fsyntax-only", 2usize), ("-E", 0usize)] {
        let r = ok(
            &d,
            &[
                "-std=c++26",
                "--target=x86_64-unknown-linux-gnu",
                mode,
                "-v",
                "-include-pch",
                "prefix.pch",
                "-fkiln-pch-snapshot=load",
                "-fkiln-dump-pp-record=dir-facts",
                "main.cpp",
            ],
        );
        if mode == "-fsyntax-only" {
            assert!(r.stderr.contains("snapshot matches; restoring it"), "{}", r.stderr);
        }
        assert!(r.stdout.contains("dir-fact "), "{mode}: {}", r.stdout);
        assert!(r.stdout.contains(" if unevaluated\n"), "{mode}: {}", r.stdout);
        assert!(r.stdout.contains(" pragma pragma=discarded\n"), "{mode}: {}", r.stdout);
        assert!(r.stdout.contains(" pragma pragma=passed_on\n"), "{mode}: {}", r.stdout);
        assert!(r.stdout.contains(" pragma pragma=executed unused_text\n"), "{mode}: {}", r.stdout);
        assert!(r.stdout.contains(" endif unused_text\n"), "{mode}: {}", r.stdout);
        assert!(
            r.stdout.contains("pragma-op ") && r.stdout.contains(" pragma=executed unused_text\n"),
            "{mode}: {}",
            r.stdout
        );
        assert!(
            r.stdout.contains(&format!(
                " client_skipped 0 carried_incs {want_carried} client_discarded false text_module_dir false\n"
            )),
            "{mode}: {}",
            r.stdout
        );
    }

    // 1b. `-imacros` records `include_macros` in both `-E` and `-fsyntax-only`.
    for mode in ["-E", "-fsyntax-only"] {
        let im = ok(
            &d,
            &[
                "-std=c++26",
                "--target=x86_64-unknown-linux-gnu",
                mode,
                "-imacros",
                "im.h",
                "-fkiln-dump-pp-record=dir-facts",
                "im_main.cpp",
            ],
        );
        assert!(im.stdout.contains(" include_macros\n"), "{mode}: {}", im.stdout);
    }

    // 2. Non-recording PCH: restore under `-fsyntax-only` gives `carried_incs 0` and `not-carried`.
    ok(
        &d,
        &[
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "prefix.h",
            "-o",
            "prefix_norec.pch",
        ],
    );
    let norec = ok(
        &d,
        &[
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-fsyntax-only",
            "-v",
            "-include-pch",
            "prefix_norec.pch",
            "-fkiln-pch-snapshot=load",
            "-fkiln-dump-pp-record=dir-facts",
            "main.cpp",
        ],
    );
    assert!(norec.stderr.contains("snapshot matches; restoring it"), "{}", norec.stderr);
    assert!(norec.stdout.contains("record incomplete: restored (not-carried"), "{}", norec.stdout);
    assert!(
        norec.stdout.contains(
            " client_skipped 0 carried_incs 0 client_discarded false text_module_dir false\n"
        ),
        "{}",
        norec.stdout
    );

    // 3. Module directives under `-fsyntax-only` vs `-E`:
    let mod_parse = ok(
        &d,
        &[
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-fsyntax-only",
            "-fkiln-dump-pp-record=dir-facts",
            "mod.cppm",
        ],
    );
    let mod_parse_lines: Vec<&str> =
        mod_parse.stdout.lines().filter(|l| l.starts_with("mod-dir ")).collect();
    assert_eq!(mod_parse_lines.len(), 4, "{mod_parse_lines:?}");
    assert!(mod_parse_lines[1].ends_with(" skipped_attrs"), "{mod_parse_lines:?}");
    assert!(mod_parse_lines[2].ends_with(" skipped_attrs"), "{mod_parse_lines:?}");
    assert!(!mod_parse_lines[0].ends_with(" skipped_attrs"), "{mod_parse_lines:?}");
    assert!(!mod_parse_lines[3].ends_with(" skipped_attrs"), "{mod_parse_lines:?}");
    assert!(
        mod_parse.stdout.contains(" text_module_dir false\n"),
        "parse mode must keep text_module_dir false: {}",
        mod_parse.stdout
    );

    let mod_pp = ok(
        &d,
        &[
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-E",
            "-fkiln-dump-pp-record=dir-facts",
            "mod.cppm",
        ],
    );
    let mod_pp_lines: Vec<&str> =
        mod_pp.stdout.lines().filter(|l| l.starts_with("mod-dir ")).collect();
    assert_eq!(mod_pp_lines.len(), 2, "{mod_pp_lines:?}");
    assert!(
        mod_pp.stdout.contains(" text_module_dir true\n"),
        "-E with non-header module directives must set text_module_dir true: {}",
        mod_pp.stdout
    );

    // 4. Existing dump modes contain zero new dir-facts lines.
    for flag in [
        "-fkiln-dump-pp-record",
        "-fkiln-dump-pp-record=source-order",
        "-fkiln-dump-pp-record=fates",
    ] {
        let existing = ok(
            &d,
            &[
                "-std=c++26",
                "--target=x86_64-unknown-linux-gnu",
                "-E",
                "-include-pch",
                "prefix.pch",
                "-fkiln-pch-snapshot=load",
                flag,
                "main.cpp",
            ],
        );
        assert!(
            !existing.stdout.contains("dir-fact ")
                && !existing.stdout.contains("mod-dir ")
                && !existing.stdout.contains("pragma-op ")
                && !existing.stdout.contains("client-skipped ")
                && !existing.stdout.contains("dir-facts-summary"),
            "{flag} must remain unchanged: {}",
            existing.stdout
        );
    }
}

/// Helper: extract all `client-skipped <file>:<lo>..<file>:<hi>` text slices
/// from a `-fkiln-dump-pp-record=dir-facts` dump given the file's source text.
fn client_skipped_slices<'a>(dump: &str, file: &str, src: &'a str) -> Vec<&'a str> {
    let prefix = format!("client-skipped {file}:");
    let mid = format!("..{file}:");
    dump.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix(&prefix)?;
            let (lo, hi) = rest.split_once(&mid)?;
            let lo: usize = lo.parse().ok()?;
            let hi: usize = hi.parse().ok()?;
            Some(&src[lo..hi])
        })
        .collect()
}

/// WP-5533: per-range `client_skipped` for valid-code attribute skips
/// (direct file tokens, macro body, macro argument, mixed, nested, partial
/// expansion, empty `()` recording nothing, both `written_refs` modes
/// byte-identical, PCH snapshot round-trip) and fail-closed whole-unit
/// `client_discarded` for `skip_until`, `skip_function_body`, and every
/// error-recovery skip loop.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5533_client_skipped_ranges_and_error_recovery_discard() {
    let valid_src = "\
[[vendor::x(foo bar 1 2)]] int v1;
[[vendor::x()]] int v_empty1;
struct Mu { int k; } mu;
void tsa_ok() __attribute__((acquire_capability(mu)));
void tsa_empty() __attribute__((acquire_capability()));
alignas(16) asm(\"\");
__attribute__((unused)) asm(\"\");
[[gnu::unused, vendor::y(a b)]] asm(\"\");
";
    let macro_src = "\
#define MB [[vendor::x(1 2)]]
#define MA(arg) __attribute__((acquire_capability(arg)))
#define MM 1 + 2
#define INN 3 4
#define OUT [[vendor::x(INN)]]
#define END_CLAUSE z)
#define START_CLAUSE [[vendor::x(p
struct Mu { int k; } mu;
MB int m_body;
void m_arg() MA(mu);
[[vendor::x(a, MM, b)]] int m_mixed;
OUT int m_nested;
[[vendor::x(w, END_CLAUSE]] int m_end;
START_CLAUSE, q)]] int m_start;
";
    let tsa_both_src = "\
struct Mutex { int x; };
struct Guarded {
    Mutex mu;
    int val __attribute__((guarded_by(mu)));
    int bad __attribute__((guarded_by(1 + )));
    void lock() __attribute__((acquire_capability(mu))) {}
    void unlock() __attribute__((release_capability())) {}
};
";
    let pch_hdr = "[[vendor::x(pch arg)]] extern int pch_v;\n";
    let pch_main = "int use_pch = pch_v;\n";

    let d = tree(
        "f7-client-skipped",
        &[
            ("valid.cpp", valid_src),
            ("macros.cpp", macro_src),
            ("tsa.cpp", tsa_both_src),
            ("pch_attr.h", pch_hdr),
            ("pch_main.cpp", pch_main),
            ("err_skip_until.cpp", "int x = (1 + ; int y;\n"),
            ("err_skip_fn_body.cpp", "void (int) { return; }\n"),
            ("err_prohibited_attr.cpp", "int (x) [[a]];\n"),
            ("err_malformed_member.cpp", "struct S { 123; int y; };\n"),
            ("err_unsupported_decl.cpp", "namespace foo bar ;\n"),
            ("err_block_template.cpp", "void f() { template<class T> void g() { int k; } }\n"),
            ("err_block_namespace.cpp", "void f() { namespace N { int k; } }\n"),
            ("err_skip_if_rest.cpp", "void f() { if (;) if consteval {} }\n"),
            ("err_finish_replay.cpp", "struct S { void f(int x = 1 2) {} };\n"),
        ],
    );

    // 1. All 3 valid-code sites record per-range `client-skipped` with `client_discarded false`,
    // and empty `()` clauses record nothing.
    let r_valid = ok(
        &d,
        &[
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-fsyntax-only",
            "-fkiln-dump-pp-record=dir-facts",
            "valid.cpp",
        ],
    );
    assert!(
        r_valid.stdout.contains(" client_discarded false "),
        "valid attribute skips must not set client_discarded:\n{}",
        r_valid.stdout
    );
    assert_eq!(
        client_skipped_slices(&r_valid.stdout, "valid.cpp", valid_src),
        vec!["foo bar 1 2", "mu", "16", "(unused)", "a b"],
        "dump:\n{}",
        r_valid.stdout
    );

    // 2. All macro expansion shapes map skipped expanded tokens to their
    // outermost invocation's file range.
    let r_macros = ok(
        &d,
        &[
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-fsyntax-only",
            "-fkiln-dump-pp-record=dir-facts",
            "macros.cpp",
        ],
    );
    assert!(
        r_macros.stdout.contains(" client_discarded false "),
        "macro attribute skips must not set client_discarded:\n{}",
        r_macros.stdout
    );
    assert_eq!(
        client_skipped_slices(&r_macros.stdout, "macros.cpp", macro_src),
        vec!["MB", "MA(mu)", "a, MM, b", "OUT", "w, END_CLAUSE", "START_CLAUSE, q"],
        "dump:\n{}",
        r_macros.stdout
    );

    // 3. Thread-safety attributes produce byte-identical `dir-facts` and `fates`
    // dumps whether `-fkiln-written-refs` is on or off (including malformed TSA args).
    for mode in ["dir-facts", "fates"] {
        let flag = format!("-fkiln-dump-pp-record={mode}");
        let off = ok(
            &d,
            &["-std=c++26", "--target=x86_64-unknown-linux-gnu", "-fsyntax-only", &flag, "tsa.cpp"],
        );
        let on = ok(
            &d,
            &[
                "-std=c++26",
                "--target=x86_64-unknown-linux-gnu",
                "-fsyntax-only",
                "-fkiln-written-refs",
                &flag,
                "tsa.cpp",
            ],
        );
        assert_eq!(
            off.stdout, on.stdout,
            "{mode} dump must match with/without -fkiln-written-refs"
        );
        if mode == "dir-facts" {
            assert!(off.stdout.contains(" client_discarded false "), "{}", off.stdout);
            assert_eq!(
                client_skipped_slices(&off.stdout, "tsa.cpp", tsa_both_src),
                vec!["mu", "1 +", "mu"],
                "{}",
                off.stdout
            );
        }
    }

    // 4. PCH snapshot round-trip preserves `client_skipped` ranges.
    ok(
        &d,
        &[
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "pch_attr.h",
            "-o",
            "pch_attr.pch",
        ],
    );
    let pch_res = ok(
        &d,
        &[
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-fsyntax-only",
            "-v",
            "-include-pch",
            "pch_attr.pch",
            "-fkiln-pch-snapshot=load",
            "-fkiln-dump-pp-record=dir-facts",
            "pch_main.cpp",
        ],
    );
    assert!(pch_res.stderr.contains("snapshot matches; restoring it"), "{}", pch_res.stderr);
    assert!(pch_res.stdout.contains(" client_discarded false "), "{}", pch_res.stdout);
    assert_eq!(
        client_skipped_slices(&pch_res.stdout, "pch_attr.h", pch_hdr),
        vec!["pch arg"],
        "{}",
        pch_res.stdout
    );

    // 5. Fail-closed whole-unit `client_discarded == true` on `skip_until`,
    // `skip_function_body`, and every error-recovery bump loop.
    for (file, extra) in [
        ("err_skip_until.cpp", &[][..]),
        ("err_skip_fn_body.cpp", &[][..]),
        ("err_prohibited_attr.cpp", &[][..]),
        ("err_malformed_member.cpp", &[][..]),
        ("err_unsupported_decl.cpp", &[][..]),
        ("err_block_template.cpp", &["-fclang-compat=22"][..]),
        ("err_block_namespace.cpp", &[][..]),
        ("err_skip_if_rest.cpp", &[][..]),
        ("err_finish_replay.cpp", &[][..]),
    ] {
        let mut args = vec![
            "-std=c++26",
            "--target=x86_64-unknown-linux-gnu",
            "-fsyntax-only",
            "-fkiln-dump-pp-record=dir-facts",
        ];
        args.extend_from_slice(extra);
        args.push(file);
        let r = run(&d, &args);
        assert_ne!(r.code, 0, "{file} must fail to compile");
        assert!(
            r.stdout.contains(" client_discarded true "),
            "{file} must set client_discarded=true:\nstdout:\n{}\nstderr:\n{}",
            r.stdout,
            r.stderr
        );
    }
}

/// Parses `compiled <file> <lo>..<hi> <ans...>` lines into a per-file map of
/// `(lo, hi, is_yes, rest_text)`.
fn parse_compiled_dump(
    stdout: &str,
) -> std::collections::BTreeMap<String, Vec<(u32, u32, bool, String)>> {
    let mut map: std::collections::BTreeMap<String, Vec<(u32, u32, bool, String)>> =
        std::collections::BTreeMap::new();
    for line in stdout.lines() {
        let rest = line
            .strip_prefix("compiled ")
            .unwrap_or_else(|| panic!("unexpected non-compiled line in =compiled dump: {line:?}"));
        let mut parts = rest.splitn(3, ' ');
        let file = parts.next().unwrap().to_owned();
        let range = parts.next().unwrap();
        let ans = parts.next().unwrap().to_owned();
        let (lo_s, hi_s) = range.split_once("..").unwrap();
        let lo: u32 = lo_s.parse().unwrap();
        let hi: u32 = hi_s.parse().unwrap();
        let is_yes = ans == "yes";
        map.entry(file).or_default().push((lo, hi, is_yes, ans));
    }
    map
}

/// Verifies K4: for every file present in both `-E` and `-fsyntax-only`
/// compiled dumps, every byte that `-E` marks `yes` is also `yes` in
/// `-fsyntax-only`.
fn assert_k4_holds(pp_stdout: &str, parse_stdout: &str, label: &str) {
    let pp_map = parse_compiled_dump(pp_stdout);
    let parse_map = parse_compiled_dump(parse_stdout);
    for (file, pp_ranges) in &pp_map {
        let Some(parse_ranges) = parse_map.get(file) else { continue };
        for &(lo, hi, is_yes, _) in pp_ranges {
            if !is_yes {
                continue;
            }
            for b in lo..hi {
                let parse_yes = parse_ranges
                    .iter()
                    .find(|&&(plo, phi, _, _)| plo <= b && b < phi)
                    .is_some_and(|x| x.2);
                assert!(
                    parse_yes,
                    "K4 violation ({label}) in {file} at byte {b}: -E answered yes, parse did not\n-E:\n{pp_stdout}\nparse:\n{parse_stdout}"
                );
            }
        }
    }
}

/// WP-5535 (section 6 items 6, 7, 9):
/// - K4 (`-E` vs `-fsyntax-only`) on C4, P12, and multi-header units;
/// - K4 exception pinned for `export module m [[gnu::unused]];` and
///   `import m [[gnu::unused]];` in both `-E` and `-fsyntax-only`;
/// - PCH restored with and without its record (`Unknown { Prefix }`, never `NotEntered`);
/// - Imported header unit BMI (`No { NotEntered }`) vs header unit built from source;
/// - Named module from declaration image (`Unknown { Prefix }`);
/// - Existing dump modes unaffected.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5535_compiled_dump_k4_modules_and_pch() {
    let target = "--target=x86_64-unknown-linux-gnu";

    // 1. C4 (`-E` vs `-fsyntax-only`): K4 + exact pragma-expansion pin.
    let c4 = "\
// c4.cpp
#define N 4
#define ALIGN 8
#pragma omp parallel num_threads(N)
#pragma pack(ALIGN)
struct S { char c; long l; };
";
    let d_c4 = tree("wp5535-c4", &[("c4.cpp", c4)]);
    let c4_pp =
        ok(&d_c4, &["-std=c++26", target, "-E", "-fkiln-dump-pp-record=compiled", "c4.cpp"]);
    let c4_parse = ok(
        &d_c4,
        &["-std=c++26", target, "-fsyntax-only", "-fkiln-dump-pp-record=compiled", "c4.cpp"],
    );
    assert_k4_holds(&c4_pp.stdout, &c4_parse.stdout, "C4");
    // Under `-E`: `4` is Unknown PassedOn, `8` is No NotExpanded.
    // Under full parse: `4` is No NotExpanded, `8` is Unknown PassedOn.
    let four_off = c4.find("N 4").unwrap() + 2;
    let eight_off = c4.find("ALIGN 8").unwrap() + 6;
    assert!(
        c4_pp.stdout.contains(&format!(
            "compiled c4.cpp {four_off}..{} unknown PassedOn at {four_off}",
            four_off + 1
        )),
        "-E C4:\n{}",
        c4_pp.stdout
    );
    assert!(
        c4_pp.stdout.contains(&format!(
            "compiled c4.cpp {eight_off}..{} no NotExpanded at {eight_off}",
            eight_off + 1
        )),
        "-E C4:\n{}",
        c4_pp.stdout
    );
    assert!(
        c4_parse.stdout.contains(&format!(
            "compiled c4.cpp {four_off}..{} no NotExpanded at {four_off}",
            four_off + 1
        )),
        "parse C4:\n{}",
        c4_parse.stdout
    );
    assert!(
        c4_parse.stdout.contains(&format!(
            "compiled c4.cpp {eight_off}..{} unknown PassedOn at {eight_off}",
            eight_off + 1
        )),
        "parse C4:\n{}",
        c4_parse.stdout
    );

    // 2. K4 across P6/P7/P8/P10/P12/C1/C2/C5/C6/C8 combined multi-header unit.
    let multi_h = "\
#pragma once
#define FIRST(a, b) a
#define QUIET(e)
#define PREREQ(maj, min) 0
#if FIRST(1, junk) && !PREREQ(4, old_name) QUIET(gone)
inline int from_h = 1;
#endif
#pragma unknown_tool opt
";
    let multi_c = "\
#include \"multi.h\"
#include \"multi.h\"
#define NEVER 99
#define SECOND(a, b) b
#define VFWD(...) SECOND(__VA_ARGS__)
int run(int v) {
  QUIET(v + 1);
  return VFWD(v, from_h);
}
#if 0
int skipped;
#endif extra_tok
";
    let d_multi = tree("wp5535-multi", &[("multi.h", multi_h), ("multi.cpp", multi_c)]);
    let m_pp =
        ok(&d_multi, &["-std=c++26", target, "-E", "-fkiln-dump-pp-record=compiled", "multi.cpp"]);
    let m_parse = ok(
        &d_multi,
        &["-std=c++26", target, "-fsyntax-only", "-fkiln-dump-pp-record=compiled", "multi.cpp"],
    );
    assert_eq!(m_pp.stdout, m_parse.stdout, "-E and parse compiled dumps must match identically");
    assert_k4_holds(&m_pp.stdout, &m_parse.stdout, "multi");

    // 3. K4 exception for module/import directives with skipped attributes.
    let mod_src = "export module m [[gnu::unused]];\nexport int mv = 1;\n";
    let use_mod_src = "import m [[gnu::unused]];\nint uv = mv;\n";
    let d_mod = tree("wp5535-mod-attr", &[("m.cppm", mod_src), ("use_m.cpp", use_mod_src)]);
    ok(&d_mod, &["-std=c++20", target, "--precompile", "m.cppm", "-o", "m.pcm"]);
    let mod_e =
        ok(&d_mod, &["-std=c++20", target, "-E", "-fkiln-dump-pp-record=compiled", "m.cppm"]);
    let mod_p = ok(
        &d_mod,
        &["-std=c++20", target, "-fsyntax-only", "-fkiln-dump-pp-record=compiled", "m.cppm"],
    );
    let use_e = ok(
        &d_mod,
        &[
            "-std=c++20",
            target,
            "-E",
            "-fmodule-file=m=m.pcm",
            "-fkiln-dump-pp-record=compiled",
            "use_m.cpp",
        ],
    );
    let use_p = ok(
        &d_mod,
        &[
            "-std=c++20",
            target,
            "-fsyntax-only",
            "-fmodule-file=m=m.pcm",
            "-fkiln-dump-pp-record=compiled",
            "use_m.cpp",
        ],
    );
    // Under `-E`: text-mode preprocessing sets `has_text_module_directive()` ->
    // whole-unit `unknown Record at 0`, preserving K4!
    assert_eq!(mod_e.stdout, format!("compiled m.cppm 0..{} unknown Record at 0\n", mod_src.len()));
    assert_eq!(
        use_e.stdout,
        format!("compiled use_m.cpp 0..{} unknown Record at 0\n", use_mod_src.len())
    );
    assert_k4_holds(&mod_e.stdout, &mod_p.stdout, "mod_attr");
    assert_k4_holds(&use_e.stdout, &use_p.stdout, "use_mod_attr");
    // Under `-fsyntax-only`: `mod_dirs` has `has_skipped_attrs = true` -> `unknown Operand` on `0..semi+1`.
    let mod_semi_end = mod_src.find(';').unwrap() + 1;
    let use_semi_end = use_mod_src.find(';').unwrap() + 1;
    assert!(
        mod_p.stdout.contains(&format!("compiled m.cppm 0..{mod_semi_end} unknown Operand at 0\n")),
        "parse m.cppm:\n{}",
        mod_p.stdout
    );
    assert!(
        mod_p.stdout.contains(&format!("compiled m.cppm {mod_semi_end}..{} yes\n", mod_src.len())),
        "parse m.cppm:\n{}",
        mod_p.stdout
    );
    assert!(
        use_p
            .stdout
            .contains(&format!("compiled use_m.cpp 0..{use_semi_end} unknown Operand at 0\n")),
        "parse use_m.cpp:\n{}",
        use_p.stdout
    );
    assert!(
        use_p
            .stdout
            .contains(&format!("compiled use_m.cpp {use_semi_end}..{} yes\n", use_mod_src.len())),
        "parse use_m.cpp:\n{}",
        use_p.stdout
    );

    // 4. PCH restored WITH its record vs WITHOUT its record.
    let pch_h = "#define PV 42\nint ph = 1;\n";
    let pch_m = "#define UNUSED 7\nint pm = PV + ph;\n";
    let d_pch = tree("wp5535-pch", &[("p.h", pch_h), ("m.cpp", pch_m)]);
    // 4a. PCH built WITH `-fkiln-pp-record`
    ok(
        &d_pch,
        &[
            "-std=c++26",
            target,
            "-fkiln-pp-record",
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "p.h",
            "-o",
            "p_rec.pch",
        ],
    );
    let with_rec = ok(
        &d_pch,
        &[
            "-std=c++26",
            target,
            "-include-pch",
            "p_rec.pch",
            "-fkiln-pch-snapshot=load",
            "-fsyntax-only",
            "-fkiln-dump-pp-record=compiled",
            "m.cpp",
        ],
    );
    assert!(
        with_rec
            .stdout
            .contains(&format!("compiled ./p.h 0..{} unknown Prefix at 0\n", pch_h.len())),
        "PCH with record:\n{}",
        with_rec.stdout
    );
    let u7 = pch_m.find('7').unwrap();
    assert!(
        with_rec
            .stdout
            .contains(&format!("compiled m.cpp {u7}..{} no NotExpanded at {u7}\n", u7 + 1)),
        "PCH with record main:\n{}",
        with_rec.stdout
    );
    // 4b. PCH built WITHOUT `-fkiln-pp-record`
    ok(
        &d_pch,
        &[
            "-std=c++26",
            target,
            "-fkiln-pch-snapshot=write",
            "-x",
            "c++-header",
            "p.h",
            "-o",
            "p_norec.pch",
        ],
    );
    let without_rec = ok(
        &d_pch,
        &[
            "-std=c++26",
            target,
            "-include-pch",
            "p_norec.pch",
            "-fkiln-pch-snapshot=load",
            "-fsyntax-only",
            "-fkiln-dump-pp-record=compiled",
            "m.cpp",
        ],
    );
    assert!(
        without_rec
            .stdout
            .contains(&format!("compiled ./p.h 0..{} unknown Prefix at 0\n", pch_h.len())),
        "PCH without record must answer Prefix (never NotEntered):\n{}",
        without_rec.stdout
    );
    assert!(!without_rec.stdout.contains("NotEntered"), "{}", without_rec.stdout);

    // 5. Header unit: imported BMI (`No { NotEntered }`) vs built from source (entered -> normal).
    let hu_src = "#ifndef HU_H\n#define HU_H\n#define HV 7\ninline int hv = HV;\n#endif\n";
    let hu_use = "import \"hu.h\";\nint u = hv + HV;\n";
    let d_hu = tree("wp5535-hu", &[("hu.h", hu_src), ("u.cpp", hu_use)]);
    ok(&d_hu, &["-std=c++20", target, "-fmodule-header", "hu.h"]);
    let hu_bmi = ok(
        &d_hu,
        &[
            "-std=c++20",
            target,
            "-fsyntax-only",
            "-fmodule-file=hu.pcm",
            "-fkiln-dump-pp-record=compiled",
            "u.cpp",
        ],
    );
    assert!(
        hu_bmi
            .stdout
            .contains(&format!("compiled ./hu.h 0..{} no NotEntered at 0\n", hu_src.len())),
        "imported header unit BMI:\n{}",
        hu_bmi.stdout
    );
    assert!(
        hu_bmi.stdout.contains(&format!("compiled u.cpp 0..{} yes\n", hu_use.len())),
        "imported header unit importer:\n{}",
        hu_bmi.stdout
    );
    let hu_from_src = ok(
        &d_hu,
        &["-std=c++20", target, "-fsyntax-only", "-fkiln-dump-pp-record=compiled", "u.cpp"],
    );
    assert!(
        hu_from_src.stdout.contains(&format!("compiled ./hu.h 0..{} yes\n", hu_src.len())),
        "header unit built from source:\n{}",
        hu_from_src.stdout
    );

    // 6. Named module imported from declaration image (`Unknown { Prefix }`).
    let nm_src = "export module N;\nexport int nv = 4;\n";
    let nm_use = "import N;\nint uv = nv;\n";
    let d_nm = tree("wp5535-nm-img", &[("n.cppm", nm_src), ("u.cpp", nm_use)]);
    ok(&d_nm, &["-std=c++20", target, "-fkiln-bmi-image", "--precompile", "n.cppm", "-o", "N.pcm"]);
    let nm_imp = ok(
        &d_nm,
        &[
            "-std=c++20",
            target,
            "-fsyntax-only",
            "-fkiln-bmi-image",
            "-fmodule-file=N=N.pcm",
            "-fkiln-dump-pp-record=compiled",
            "u.cpp",
        ],
    );
    assert!(
        nm_imp
            .stdout
            .contains(&format!("compiled n.cppm 0..{} unknown Prefix at 0\n", nm_src.len())),
        "named module declaration image:\n{}",
        nm_imp.stdout
    );
    assert!(
        nm_imp.stdout.contains(&format!("compiled u.cpp 0..{} yes\n", nm_use.len())),
        "named module importer:\n{}",
        nm_imp.stdout
    );

    // 7. Existing dump modes emit zero `compiled ` lines.
    for flag in [
        "-fkiln-dump-pp-record",
        "-fkiln-dump-pp-record=source-order",
        "-fkiln-dump-pp-record=fates",
        "-fkiln-dump-pp-record=dir-facts",
    ] {
        let ex = ok(&d_multi, &["-std=c++26", target, "-E", flag, "multi.cpp"]);
        assert!(
            !ex.stdout.lines().any(|l| l.starts_with("compiled ")),
            "{flag} must not print compiled lines:\n{}",
            ex.stdout
        );
    }
}

/// WP-5535 end-to-end driver pin for `NotKnown::ClientSkipped`,
/// `PragmaDisposition::None` (`NotKnown::Operand`), and error-recovery
/// `client_discarded` (`NotKnown::Record`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5535_client_skipped_and_ineffective_pragma_end_to_end() {
    let target = "--target=x86_64-unknown-linux-gnu";
    let src = "\
#pragma once
#pragma GCC diagnostic pop
#define MB [[vendor::x(1 2)]]
#define MA(arg) __attribute__((acquire_capability(arg)))
#define DROP(unused) [[vendor::x(3)]]
#define MM 4 + 5
struct Mu { int k; } mu;
[[vendor::x(foo bar)]] int v_direct;
[[vendor::x()]] int v_empty;
MB int m_body;
void m_arg() MA(mu);
DROP(dead_arg) int m_drop;
[[vendor::x(MM)]] int m_dual_skip;
int m_dual_live = MM;
";
    let d = tree("wp5535-cs-e2e", &[("cs.cpp", src), ("err.cpp", "int x = (1 + ; int y;\n")]);

    let r = ok(
        &d,
        &["-std=c++26", target, "-fsyntax-only", "-fkiln-dump-pp-record=compiled", "cs.cpp"],
    );
    let ranges = parse_compiled_dump(&r.stdout).remove("cs.cpp").expect("cs.cpp in dump");
    let ans_at = |off: u32| -> String {
        ranges
            .iter()
            .find(|&&(lo, hi, _, _)| lo <= off && off < hi)
            .unwrap_or_else(|| panic!("no range covering {off} in:\n{}", r.stdout))
            .3
            .clone()
    };

    // Ineffective pragmas: `#pragma` head is `yes`, rest is `unknown Operand`.
    let once_off = src.find("once").unwrap() as u32;
    let pop_off = src.find("GCC diagnostic pop").unwrap() as u32;
    assert_eq!(ans_at(0), "yes");
    assert!(ans_at(once_off).starts_with("unknown Operand"), "{}", r.stdout);
    assert!(ans_at(pop_off).starts_with("unknown Operand"), "{}", r.stdout);

    // Direct skipped attribute args -> `unknown ClientSkipped`; surrounding decl -> `yes`.
    let foo_off = src.find("foo bar").unwrap() as u32;
    let v_direct_off = src.find("v_direct").unwrap() as u32;
    assert!(ans_at(foo_off).starts_with("unknown ClientSkipped"), "{}", r.stdout);
    assert_eq!(ans_at(v_direct_off), "yes");

    // Empty `()` records nothing -> whole line is `yes`.
    let empty_off = src.find("[[vendor::x()]]").unwrap() as u32;
    for b in empty_off..empty_off + "[[vendor::x()]] int v_empty;".len() as u32 {
        assert_eq!(ans_at(b), "yes", "empty () line byte {b} must be yes:\n{}", r.stdout);
    }

    // Object-like macro `MB`: BOTH the invocation `MB` AND `#define MB`'s `1 2` are `ClientSkipped`!
    let mb_call = src.find("MB int m_body;").unwrap() as u32;
    let mb_body_1 = src.find("1 2").unwrap() as u32;
    let m_body_off = src.find("m_body").unwrap() as u32;
    assert!(ans_at(mb_call).starts_with("unknown ClientSkipped"), "{}", r.stdout);
    assert!(ans_at(mb_body_1).starts_with("unknown ClientSkipped"), "{}", r.stdout);
    assert_eq!(ans_at(m_body_off), "yes");

    // Function-like `MA(mu)`: `MA`, `(`, `mu`, `)` are `ClientSkipped`; `arg` in `#define MA` is `ClientSkipped`.
    let fn_macro_call = src.find("MA(mu)").unwrap() as u32;
    let fn_macro_arg = fn_macro_call + 3;
    let fn_macro_body =
        src.find("acquire_capability(arg)").unwrap() as u32 + "acquire_capability(".len() as u32;
    assert!(ans_at(fn_macro_call).starts_with("unknown ClientSkipped"), "{}", r.stdout);
    assert!(ans_at(fn_macro_arg).starts_with("unknown ClientSkipped"), "{}", r.stdout);
    assert!(ans_at(fn_macro_body).starts_with("unknown ClientSkipped"), "{}", r.stdout);

    // `DROP(dead_arg)`: `dead_arg` is dropped before delivery -> `no Dropped`! `3` in body -> `ClientSkipped`.
    let dead_off = src.find("dead_arg").unwrap() as u32;
    let drop_3 = src.find("[[vendor::x(3)]]").unwrap() as u32 + "[[vendor::x(".len() as u32;
    assert!(ans_at(dead_off).starts_with("no Dropped"), "{}", r.stdout);
    assert!(ans_at(drop_3).starts_with("unknown ClientSkipped"), "{}", r.stdout);

    // Dual-use `MM`: skipped site is `ClientSkipped`, live site is `yes`, `#define MM` body is `yes`!
    let mm_skip = src.find("[[vendor::x(MM)]]").unwrap() as u32 + "[[vendor::x(".len() as u32;
    let mm_live = src.find("m_dual_live = MM;").unwrap() as u32 + "m_dual_live = ".len() as u32;
    let mm_body = src.find("4 + 5").unwrap() as u32;
    assert!(ans_at(mm_skip).starts_with("unknown ClientSkipped"), "{}", r.stdout);
    assert_eq!(ans_at(mm_live), "yes");
    assert_eq!(ans_at(mm_body), "yes");

    // Error-recovery `client_discarded` -> whole-unit `unknown Record at 0`.
    let r_err = run(
        &d,
        &["-std=c++26", target, "-fsyntax-only", "-fkiln-dump-pp-record=compiled", "err.cpp"],
    );
    assert_ne!(r_err.code, 0);
    assert_eq!(r_err.stdout, "compiled err.cpp 0..22 unknown Record at 0\n");
}

#[test]
#[ignore = "parses <bits/stdc++.h> and measures first-query and per-query PpRecord::compiled timing"]
#[allow(clippy::cast_precision_loss)]
fn wp5535_measure_stdcxx_compiled_query_cost() {
    use std::collections::BTreeMap;
    use std::time::Instant;

    let d = tree("wp5535-stdcxx-bench", &[("all.cpp", "#include <bits/stdc++.h>\n")]);
    let args = vec![
        "-std=c++26".to_owned(),
        "-fsyntax-only".to_owned(),
        "-fkiln-pp-record".to_owned(),
        "-fkiln-decl-extents".to_owned(),
        d.join("all.cpp").to_str().unwrap().to_owned(),
    ];
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.pp_record = true;
    let rep = kiln_driver::front_end::run_front_end("kiln++", &args, opts, |fe| {
        let rec = fe.pp.record().expect("pp record enabled");
        let mut ranges: Vec<(kiln_source::FileId, u32, u32)> = Vec::new();
        for idx in 1..=fe.ast.decls.len() {
            let id = kiln_ast::DeclId::new(u32::try_from(idx).unwrap());
            if let Some(ext) = fe.ast.decl_extent(id) {
                let lo_loc = fe.sm.expansion_loc(ext.full.lo);
                let hi_loc = fe.sm.expansion_loc(ext.full.hi);
                if let (Some((f1, lo)), Some((f2, hi))) =
                    (fe.sm.offset_of(lo_loc), fe.sm.offset_of(hi_loc))
                    && f1 == f2
                    && lo < hi
                {
                    ranges.push((f1, lo, hi));
                }
            }
        }
        ranges.sort_unstable();
        ranges.dedup();
        assert!(!ranges.is_empty(), "expected decl ranges in <bits/stdc++.h>");

        let bytes_before = rec.bytes();
        let t0 = Instant::now();
        let first = rec.compiled(fe.sm, ranges[0].0, ranges[0].1..ranges[0].2);
        let first_elapsed = t0.elapsed();
        let bytes_after = rec.bytes();

        let t1 = Instant::now();
        let mut yes = 0usize;
        let mut no_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut unk_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        for &(f, lo, hi) in &ranges {
            match rec.compiled(fe.sm, f, lo..hi) {
                kiln_pp::Compiled::Yes => yes += 1,
                kiln_pp::Compiled::No { why, .. } => {
                    *no_counts.entry(why.as_str()).or_default() += 1;
                }
                kiln_pp::Compiled::Unknown { why, .. } => {
                    *unk_counts.entry(why.as_str()).or_default() += 1;
                }
            }
        }
        let all_elapsed = t1.elapsed();
        let us_per_query = all_elapsed.as_secs_f64() * 1e6 / (ranges.len() as f64);
        eprintln!(
            "WP-5535 <bits/stdc++.h> -std=c++26: decl_ranges={} first={first:?} first_query={:.3}ms all_queries={:.3}ms ({:.3}us/query) rec_bytes_before={} rec_bytes_after={} delta={} yes={} no={no_counts:?} unknown={unk_counts:?}",
            ranges.len(),
            first_elapsed.as_secs_f64() * 1e3,
            all_elapsed.as_secs_f64() * 1e3,
            us_per_query,
            bytes_before,
            bytes_after,
            bytes_after.saturating_sub(bytes_before),
            yes,
        );
    })
    .expect("run_front_end must succeed");
    assert_eq!(rep.errors, 0, "<bits/stdc++.h> errors: {:?}", rep.first_error);
}
