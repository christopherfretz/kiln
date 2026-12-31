//! The PCH snapshot end to end through `kiln++` (spec/pch.md).
//!
//! - [`product`] (WP-1392): the modes, the identity refusing with the
//!   first differing component named (`-v`), options that cannot change
//!   the prefix not refusing, the file check (modification time first,
//!   the content when it differs, `-fkiln-pch-validate=content`), the
//!   section header, and `=check`. Every refusal replays the header
//!   ([cpp.include]/2: the result is as if the header were included).
//! - [`behaviour`] (WP-1394): the diagnostics policy (clang's: the
//!   header's own diagnostics are not shown again), `-verify` consumers,
//!   C headers, prefixes that end with open state, the `-MD` list, and
//!   chained and module consumers. Each restored compile is compared with
//!   the replay of the same PCH ([cpp.include]); where clang's PCH is the
//!   reference, clang++-19's output is checked when it is installed.
//! - [`reproducible`] (WP-1415): the same PCH built twice is the same
//!   bytes; built in another directory, only the paths differ.
#![forbid(unsafe_code)]

mod scratch;

/// WP-1392: identity, validation, modes and the section header.
mod product {

    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, SystemTime};

    use kiln_pp::bmi;

    fn kilnpp() -> PathBuf {
        Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
    }

    fn scratch(name: &str) -> crate::scratch::ScratchDir {
        let d = crate::scratch::scratch(name);
        std::fs::create_dir_all(d.join("sys")).unwrap();
        d
    }

    struct Out {
        code: i32,
        stdout: String,
        stderr: String,
    }

    fn kiln(dir: &Path, args: &[&str]) -> Out {
        let o = Command::new(kilnpp())
            .args(args)
            .current_dir(dir)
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
        let o = kiln(dir, args);
        assert_eq!(o.code, 0, "kiln++ {args:?}:\n{}", o.stderr);
        o
    }

    /// The `-v` snapshot notes of a run.
    fn notes(o: &Out) -> Vec<&str> {
        o.stderr.lines().filter(|l| l.contains("': snapshot ")).collect()
    }

    /// The single snapshot note of a run, after `snapshot `.
    fn note(o: &Out) -> String {
        let n = notes(o);
        assert_eq!(n.len(), 1, "{}", o.stderr);
        n[0].split_once("': snapshot ").map(|(_, w)| w.to_owned()).unwrap_or_default()
    }

    /// The prefix: a user header including a system one.
    const HEADER: &str = "#include <s.h>\nstruct S { int a; };\ninline int f() { return V; }\n";
    const SYS: &str = "#define V 1\n";
    const MAIN: &str = "int x[V];\nint main() { S s{f()}; return s.a - 1; }\n";

    /// A directory with the prefix built into `h.pch` with `flags` and
    /// `-fkiln-pch-snapshot`.
    fn built(name: &str, flags: &[&str]) -> crate::scratch::ScratchDir {
        let d = scratch(name);
        std::fs::write(d.join("h.h"), HEADER).unwrap();
        std::fs::write(d.join("sys/s.h"), SYS).unwrap();
        std::fs::write(d.join("t.cpp"), MAIN).unwrap();
        let mut a = vec!["-std=c++20", "-isystem", "sys", "-fkiln-pch-snapshot", "-v"];
        a.extend_from_slice(flags);
        a.extend_from_slice(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
        let o = ok(&d, &a);
        assert_eq!(note(&o), "written", "{}", o.stderr);
        d
    }

    /// The consumer's command line: the producer's flags, the PCH, `extra`.
    fn consume<'a>(extra: &[&'a str]) -> Vec<&'a str> {
        let mut a = vec!["-std=c++20", "-isystem", "sys", "-include-pch", "h.pch", "-v"];
        a.extend_from_slice(extra);
        a.extend_from_slice(&["-fsyntax-only", "t.cpp"]);
        a
    }

    const USED: &str = "matches; restoring it";

    // WP-4171, [meta.reflection.layout]: both the reflected typedef
    // alignment and the canonical argument survive snapshot restore.
    #[test]
    fn reflected_typedef_alignment_survives_restore() {
        let d = scratch("reflected_typedef_alignment");
        std::fs::write(
            d.join("h.h"),
            r"
namespace std::meta {
using info = decltype(^^int);
consteval decltype(sizeof 0) alignment_of(info);
template<class T> consteval info reflect_constant(const T&);
template<class T> consteval T extract(info);
}
typedef int Aligned [[gnu::aligned(16)]];
constexpr auto saved = ^^const Aligned;
constexpr auto wrapped = std::meta::reflect_constant(saved);
template<decltype(saved) R> struct Hold {
  static constexpr auto align = std::meta::alignment_of(R);
};
struct SplicedAligned {
  char c;
  typename [: saved :] a = 0;
};
static_assert(Hold<saved>::align == 16);
static_assert(sizeof(SplicedAligned) == 32 && alignof(SplicedAligned) == 16);
",
        )
        .unwrap();
        std::fs::write(
            d.join("t.cpp"),
            r"
static_assert(std::meta::alignment_of(saved) == 16);
static_assert(saved == (^^const int));
static_assert(wrapped == std::meta::reflect_constant(^^const int));
static_assert(std::meta::alignment_of(std::meta::extract<std::meta::info>(wrapped)) == 16);
static_assert(Hold<saved>::align == 16);
static_assert(__is_same(Hold<saved>, Hold<^^const int>));
static_assert(sizeof(SplicedAligned) == 32 && alignof(SplicedAligned) == 16);
static_assert(__builtin_offsetof(SplicedAligned, a) == 16);
static_assert(alignof(typename [: saved :]) == 16);
",
        )
        .unwrap();
        ok(&d, &["-std=c++26", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let loaded =
            ok(&d, &["-std=c++26", "-include-pch", "h.pch", "-v", "-fsyntax-only", "t.cpp"]);
        assert_eq!(note(&loaded), USED, "{}", loaded.stderr);
    }

    // [expr.sizeof], WP-5906: the evaluator's array types over a class that
    // is incomplete at the end of the prefix are the complete class's in the
    // consumer, as in the text; so are those completed inside the prefix.
    #[test]
    fn array_of_class_completed_after_restore() {
        let d = scratch("array_completed_later");
        std::fs::write(
            d.join("h.h"),
            r"#pragma once
struct S;
constexpr S (*rows)[2][3] = nullptr;
static_assert(rows == nullptr);
struct D;
constexpr D (*later)[3] = nullptr;
static_assert(later == nullptr);
struct D { long a, b; };
inline constexpr unsigned long size = sizeof(D[3]);
enum E { A, B = ((E(*)[3])0 == nullptr), C = 1LL << 40 };
inline constexpr E big = C;
enum { bound = sizeof(E[3]) };
inline constexpr unsigned long unbounded = alignof(D[]);
template <class T> struct Pair { T a, b; };
struct Cell { _Atomic(Pair<int>) v; char z; };
inline constexpr unsigned long cell = sizeof(Cell);
template <class T> struct Slot { _Atomic(Pair<T>) v; char z; };
",
        )
        .unwrap();
        std::fs::write(
            d.join("t.cpp"),
            r"
struct alignas(8) S { int a, b; };
static_assert(sizeof(S[3]) == 24 && alignof(S[3]) == 8 && sizeof(S[2][3]) == 48);
constexpr S k[2][3] = {{{1, 2}, {3, 4}, {5, 6}}, {{7, 8}, {9, 10}, {11, 12}}};
constexpr const S (*p)[3] = k;
static_assert(p[1][2].b == 12 && &p[1] - &p[0] == 1);
static_assert(size == 48 && sizeof(D[3]) == 48);
static_assert(sizeof(E[3]) == 24 && bound == 24 && big == C);
static_assert(unbounded == 8 && alignof(S[]) == 8 && alignof(D[][2]) == 8);
static_assert(cell == 16 && sizeof(Cell) == 16 && sizeof(Slot<short>) == 8);
int array[bound == 24 ? 1 : -1];
",
        )
        .unwrap();
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            ok(&d, &["-std=c++20", level, "-include", "h.h", "-fsyntax-only", "t.cpp"]);
            ok(&d, &["-std=c++20", level, "-x", "c++-header", "h.h", "-o", "h.pch"]);
            let a = ["-std=c++20", level, "-include-pch", "h.pch", "-v", "-fsyntax-only", "t.cpp"];
            let loaded = ok(&d, &a);
            assert_eq!(note(&loaded), USED, "{}", loaded.stderr);
        }
    }

    /// The modes: the default and bare (both sides), `=write` and `=load`
    /// (one side each), `-fno-` (neither), the last one winning.
    #[test]
    fn modes() {
        let d = built("modes", &[]);
        assert_eq!(note(&ok(&d, &consume(&["-fkiln-pch-snapshot"]))), USED);
        assert_eq!(note(&ok(&d, &consume(&["-fkiln-pch-snapshot=load"]))), USED);
        assert!(notes(&ok(&d, &consume(&["-fkiln-pch-snapshot=write"]))).is_empty());
        // WP-1404: no option is `-fkiln-pch-snapshot`.
        assert_eq!(note(&ok(&d, &consume(&[]))), USED);
        let off = ["-fkiln-pch-snapshot", "-fno-kiln-pch-snapshot"];
        assert!(notes(&ok(&d, &consume(&off))).is_empty());
        assert!(notes(&ok(&d, &consume(&["-fno-kiln-pch-snapshot"]))).is_empty());
        // The default producer writes the section; `-fno-` writes none,
        // and the default consumer of that PCH replays with a `-v` note
        // only.
        let producer = |extra: &[&str], out: &str| {
            let mut a = vec!["-std=c++20", "-isystem", "sys", "-v"];
            a.extend_from_slice(extra);
            a.extend_from_slice(&["-x", "c++-header", "h.h", "-o", out]);
            ok(&d, &a)
        };
        assert_eq!(note(&producer(&[], "dflt.pch")), "written");
        let o = producer(&["-fno-kiln-pch-snapshot"], "none.pch");
        assert!(notes(&o).is_empty(), "{}", o.stderr);
        let mut c = consume(&[]);
        c[4] = "none.pch";
        let o = ok(&d, &c);
        assert_eq!(note(&o), "not used: the PCH has no snapshot section", "{}", o.stderr);
        assert!(!o.stderr.contains("warning:"), "{}", o.stderr);
        // A producer with `=load` writes no section.
        let o = ok(
            &d,
            &["-std=c++20", "-isystem", "sys", "-fkiln-pch-snapshot=load", "-x"]
                .into_iter()
                .chain(["c++-header", "h.h", "-o", "n.pch"])
                .collect::<Vec<_>>(),
        );
        assert!(notes(&o).is_empty(), "{}", o.stderr);
        let n = kiln(&d, &consume(&["-fkiln-pch-snapshot=sometimes"]));
        assert_ne!(n.code, 0);
        assert!(n.stderr.contains("invalid value 'sometimes'"), "{}", n.stderr);
    }

    /// Options that cannot change the prefix's state do not refuse it; each
    /// that can is named, and the compile replays (spec/pch.md
    /// "Identity").
    #[test]
    fn identity_components() {
        let d = built("identity", &["-Wshadow", "-Wunused-variable"]);
        let used = |extra: &[&str]| {
            let mut a = vec!["-Wshadow", "-Wunused-variable"];
            a.extend_from_slice(extra);
            a.push("-fkiln-pch-snapshot");
            assert_eq!(note(&ok(&d, &consume(&a))), USED, "{extra:?}");
        };
        used(&[]);
        used(&["-g", "-MD", "-MF", "t.d", "-ferror-limit=2", "-fcolor-diagnostics"]);
        used(&["-fdump-ast=locs", "-fkiln-pch-validate=content", "-include", "sys/s.h"]);
        // WP-1403: another search list restores when every lookup finds
        // what it found (tests/pch_snapshot_search.rs has the rest).
        used(&["-I", "."]);
        // The `-W` options commute: the policy is the same.
        let swapped = consume(&["-Wunused-variable", "-Wshadow", "-fkiln-pch-snapshot"]);
        assert_eq!(note(&ok(&d, &swapped)), USED);
        let refused = |extra: &[&str], why: &str| {
            let mut a = vec!["-Wshadow", "-Wunused-variable"];
            a.extend_from_slice(extra);
            a.push("-fkiln-pch-snapshot");
            let o = ok(&d, &consume(&a));
            let n = note(&o);
            assert!(n.starts_with(&format!("not used: {why}")), "{extra:?}: {n}");
        };
        refused(
            &["-DNEW=1"],
            "-D/-U list differs at line 1: '<end>' (producer) vs '-DNEW=1' (here)",
        );
        refused(&["-Wextra"], "warning policy differs");
        refused(&["-fmacro-prefix-map=/x=/y"], "prefix maps differ");
        refused(&["-fkiln-source-path-style=gcc"], "source path style differs");
        refused(&["-fconstexpr-steps=12345"], "options differ at line");
        // Without the `-W` options at all.
        let o = ok(&d, &consume(&["-fkiln-pch-snapshot"]));
        assert!(note(&o).starts_with("not used: warning policy differs"), "{}", o.stderr);
    }

    /// Sets `path`'s modification time.
    fn set_mtime(path: &Path, t: SystemTime) {
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(t).unwrap();
    }

    fn mtime(path: &Path) -> SystemTime {
        std::fs::metadata(path).unwrap().modified().unwrap()
    }

    /// The file check: a touched file with the same text is accepted (after
    /// hashing), a file with the recorded time but another size is refused,
    /// and the content mode reads every file. The system header is not
    /// checked by replay (clang does not check system input files), so the
    /// compile goes on by replaying it.
    #[test]
    fn file_check() {
        let d = built("files", &[]);
        let s = d.join("sys/s.h");
        let t0 = mtime(&s);
        set_mtime(&s, t0 + Duration::from_secs(5));
        assert_eq!(note(&ok(&d, &consume(&["-fkiln-pch-snapshot"]))), USED);
        // Same size, other text, the recorded time: `mtime` trusts it (as
        // clang does; a compile that then reads the edited text ends with a
        // fatal error: `behaviour::prefix_file_changed_after_the_check`),
        // `content` does not.
        std::fs::write(&s, "#define V 2\n").unwrap();
        set_mtime(&s, t0);
        assert_eq!(note(&kiln(&d, &consume(&["-fkiln-pch-snapshot"]))), USED);
        let o = ok(&d, &consume(&["-fkiln-pch-snapshot", "-fkiln-pch-validate=content"]));
        assert_eq!(note(&o), "not used: 'sys/s.h' changed");
        // Another size, the recorded time.
        std::fs::write(&s, "#define V 1 \n").unwrap();
        set_mtime(&s, t0);
        let o = ok(&d, &consume(&["-fkiln-pch-snapshot"]));
        assert_eq!(note(&o), "not used: 'sys/s.h' changed size");
        std::fs::remove_file(&s).unwrap();
        let o = kiln(&d, &consume(&["-fkiln-pch-snapshot"]));
        assert!(
            notes(&o).iter().any(|n| n.ends_with("not used: 'sys/s.h' is gone")),
            "{}",
            o.stderr
        );
    }

    /// A rewrite of a section's bytes.
    type Edit = dyn Fn(&[u8]) -> Vec<u8>;

    /// `pch` with its snapshot section's bytes replaced by `edit(bytes)`:
    /// the section block, the record's `image` line and its `end` checksum
    /// written again (spec/pch.md "File layout").
    fn with_section(pch: &[u8], edit: impl Fn(&[u8]) -> Vec<u8>) -> Vec<u8> {
        let at = pch.windows(5).position(|w| w == b"\nend ").unwrap();
        let text_end = at + 1 + pch[at + 1..].iter().position(|&b| b == b'\n').unwrap() + 1;
        let text = std::str::from_utf8(&pch[..=at]).unwrap();
        let mut sections = bmi::read_sections(&pch[text_end..]).unwrap();
        for s in &mut sections {
            if s.tag == bmi::SECTION_SNAPSHOT {
                s.bytes = edit(&s.bytes);
            }
        }
        let block = bmi::write_sections(&sections);
        let mut out = String::new();
        for line in text.lines() {
            if line.starts_with("image ") {
                let _ =
                    writeln!(out, "image {}\t{:016x}", block.len(), bmi::block_checksum(&block));
            } else {
                out.push_str(line);
                out.push('\n');
            }
        }
        let sum = bmi::checksum(out.as_bytes());
        let _ = writeln!(out, "end {sum:016x}");
        let mut bytes = out.into_bytes();
        bytes.extend_from_slice(&block);
        bytes
    }

    /// The current snapshot format version: the last line of the
    /// checked-in format record (`FORMAT_VERSION` is crate-private), so
    /// a version bump does not edit these tests.
    fn format_version() -> u32 {
        include_str!("../pch-snapshot-format.txt")
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty() && !l.starts_with('#'))
            .and_then(|l| l.split_once(' '))
            .and_then(|(v, _)| v.parse().ok())
            .expect("pch-snapshot-format.txt has a `<version> <hash>` line")
    }

    fn with_identity_component(pch: &[u8], name: &str, value: Option<&str>) -> Vec<u8> {
        with_section(pch, |bytes| {
            let (header, body) = bytes.split_at(12); // magic and format version
            let mut reader = kiln_snap::Reader::new(body);
            let hash: u64 = reader.get().unwrap();
            let mut id: Vec<(String, String)> = reader.get().unwrap();
            let index = id.iter().position(|(key, _)| key == name).unwrap();
            if let Some(value) = value {
                value.clone_into(&mut id[index].1);
            } else {
                id.remove(index);
            }
            let mut writer = kiln_snap::Writer::new();
            writer.put(&hash);
            writer.put(&id);
            [header, &writer.into_bytes(), &body[reader.offset()..]].concat()
        })
    }

    /// A truncated, a foreign and an old-version section are refused before
    /// anything is decoded; the compile replays.
    #[test]
    fn section_header() {
        let d = built("header", &[]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        // The rewrite itself keeps the section usable.
        std::fs::write(d.join("h.pch"), with_section(&pch, <[u8]>::to_vec)).unwrap();
        assert_eq!(note(&ok(&d, &consume(&["-fkiln-pch-snapshot"]))), USED);
        let old = format!("its section has format version 0, expected {}", format_version());
        // The last version without definition-only routes (WP-5764).
        let without = format!("its section has format version 353, expected {}", format_version());
        // The last version without the judged checks (WP-6214).
        let before = format!("its section has format version 396, expected {}", format_version());
        let cases: [(&str, Box<Edit>); 5] = [
            ("its section is truncated (no header)", Box::new(|b: &[u8]| b[..5].to_vec())),
            (
                "its section is not a kiln snapshot (bad magic)",
                Box::new(|b: &[u8]| [b"FOREIGN!".as_slice(), &b[8..]].concat()),
            ),
            (&old, Box::new(|b: &[u8]| [&b[..8], &[0, 0, 0, 0][..], &b[12..]].concat())),
            (
                &without,
                Box::new(|b: &[u8]| [&b[..8], &353_u32.to_le_bytes()[..], &b[12..]].concat()),
            ),
            (
                &before,
                Box::new(|b: &[u8]| [&b[..8], &396_u32.to_le_bytes()[..], &b[12..]].concat()),
            ),
        ];
        for (why, edit) in cases {
            std::fs::write(d.join("h.pch"), with_section(&pch, edit)).unwrap();
            let o = ok(&d, &consume(&["-fkiln-pch-snapshot"]));
            assert_eq!(note(&o), format!("not used: {why}"));
        }
    }

    /// WP-5997: the snapshot of a kiln whose lookup in `S::f` stopped at the
    /// linkage specification (format 363 is the last one) holds the call of
    /// `g(int)`: refused, and the header, where `g(1.5)` means `M::g`, is read.
    #[test]
    fn lookup_past_a_block_refuses_an_older_snapshot() {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let d = scratch("stopped-at-block");
            let header = "extern \"C++\" { struct S { static constexpr int f(); }; }\n\
                          constexpr int g(int) { return 1; }\n\
                          namespace M { constexpr int g(double) { return 2; } }\n\
                          using namespace M;\n\
                          constexpr int S::f() { return g(1.5); }\n\
                          constexpr int cv = S::f();\n";
            std::fs::write(d.join("h.h"), header).unwrap();
            std::fs::write(d.join("t.cpp"), "static_assert(cv == 2 && S::f() == 2);\n").unwrap();
            let build = ["-std=c++20", "-isystem", "sys", compat, "-fkiln-pch-snapshot"];
            ok(&d, &[&build[..], &["-x", "c++-header", "h.h", "-o", "h.pch"]].concat());
            assert_eq!(note(&ok(&d, &consume(&[compat]))), USED);
            let pch = std::fs::read(d.join("h.pch")).unwrap();
            let older = |b: &[u8]| [&b[..8], &363_u32.to_le_bytes()[..], &b[12..]].concat();
            std::fs::write(d.join("h.pch"), with_section(&pch, older)).unwrap();
            let version = format_version();
            let why = format!("not used: its section has format version 363, expected {version}");
            assert_eq!(note(&ok(&d, &consume(&[compat]))), why);
        }
    }

    /// WP-4050, WP-4107: old closure numbers can be stored in a snapshot of the
    /// same schema from a build with the same version and no commit ID.
    #[test]
    fn old_closure_numbering_replays() {
        let d = built("old-closure-numbering", &[]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let old_versions = [None, Some("2"), Some("3"), Some("4"), Some("5"), Some("6")]
            .map(|policy| with_identity_component(&pch, "Itanium closure numbering", policy));
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(d.join("h.pch"), &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            for old in &old_versions {
                std::fs::write(d.join("h.pch"), old).unwrap();
                let replay = ok(&d, &args);
                assert_eq!(note(&replay), "not used: Itanium closure numbering differs");
                assert!(replay.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replay.stderr);
            }
        }
    }

    /// WP-4553: an instantiated friend in the old snapshot can carry a
    /// different classification even when the layout and build ID agree.
    #[test]
    fn old_member_like_constrained_friend_policy_replays() {
        let compat = "-fclang-compat=22";
        let d = built("old-member-like-constrained-friends", &[compat]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old_versions = [None, Some("1")]
            .map(|policy| with_identity_component(&pch, "member-like constrained friends", policy));
        for flags in [[compat].as_slice(), &[compat, "-Xclang", "-fno-validate-pch"]] {
            let args = consume(flags);
            std::fs::write(&path, &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            for old in &old_versions {
                std::fs::write(&path, old).unwrap();
                let replay = ok(&d, &args);
                assert_eq!(note(&replay), "not used: member-like constrained friends differ");
                assert!(replay.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replay.stderr);
            }
        }
    }

    /// WP-4558: the attribute policy is required even when the snapshot
    /// schema and the producer record match.
    #[test]
    fn old_attribute_parameter_indices_replay() {
        let d = built("old-attribute-parameter-indices", &[]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let old_versions = [None, Some("0")]
            .map(|policy| with_identity_component(&pch, "attribute parameter indices", policy));
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(d.join("h.pch"), &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            for old in &old_versions {
                std::fs::write(d.join("h.pch"), old).unwrap();
                let replay = ok(&d, &args);
                assert_eq!(note(&replay), "not used: attribute parameter indices differ");
                assert!(replay.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replay.stderr);
            }
        }
    }

    /// WP-6087: a snapshot that holds `T{T{}}` as `T{}` is not used, even
    /// when the schema and the build agree.
    #[test]
    fn old_elided_list_casts_replay() {
        let d = built("old-elided-list-casts", &[]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let old_versions = [None, Some("0")]
            .map(|policy| with_identity_component(&pch, "elided list casts", policy));
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(d.join("h.pch"), &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            for old in &old_versions {
                std::fs::write(d.join("h.pch"), old).unwrap();
                let replay = ok(&d, &args);
                assert_eq!(note(&replay), "not used: elided list casts differ");
                assert!(replay.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replay.stderr);
            }
        }
    }

    /// [support.srcloc.cons], WP-5556: a snapshot whose source-location
    /// values are those of a macro invocation's start is not used, even
    /// when the schema and the build agree.
    #[test]
    fn old_source_location_positions_replay() {
        let d = built("old-source-location-positions", &[]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let old_versions = [None, Some("0")]
            .map(|policy| with_identity_component(&pch, "source-location positions", policy));
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(d.join("h.pch"), &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            for old in &old_versions {
                std::fs::write(d.join("h.pch"), old).unwrap();
                let replay = ok(&d, &args);
                assert_eq!(note(&replay), "not used: source-location positions differ");
                assert!(replay.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replay.stderr);
            }
        }
    }

    /// WP-5674: the producer's record of the variable template definitions
    /// to instantiate decides what a consumer defines. An older one missed
    /// `M::m<int *>` here: a restored snapshot left it undefined.
    #[test]
    fn old_variable_template_definitions_replay() {
        let d = scratch("old-variable-template-definitions");
        std::fs::write(
            d.join("h.h"),
            "struct M { template<class T> static T m; template<class T> static T m<T *>; };\n\
             struct D { int id; D() : id(7) {} };\n\
             template<class T> T M::m<T *>;\n\
             inline int in_header() { return M::m<D *>.id; }\n",
        )
        .unwrap();
        std::fs::write(d.join("use.cpp"), "int use() { return in_header(); }\n").unwrap();
        ok(&d, &["-std=c++20", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old = [None, Some("0")]
            .map(|policy| with_identity_component(&pch, "variable template definitions", policy));
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let base = ["-std=c++20", "-v", "-S", "-emit-llvm", "-include-pch", "h.pch", "use.cpp"];
            let args = [&base[..], flags, &["-o", "-"]].concat();
            std::fs::write(&path, &pch).unwrap();
            let restored = ok(&d, &args);
            assert_eq!(note(&restored), USED);
            assert!(restored.stdout.contains("@_ZN1M1mIP1DEE = linkonce_odr"));
            for old in &old {
                std::fs::write(&path, old).unwrap();
                let replay = ok(&d, &args);
                assert_eq!(note(&replay), "not used: variable template definitions differ");
                assert!(replay.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replay.stderr);
                assert_eq!(replay.stdout, restored.stdout);
            }
        }
    }

    /// [namespace.udir]/2, WP-4655. A prefix can carry a call bound using a
    /// semantic namespace even though the directive is written outside it.
    #[test]
    fn old_block_using_directive_lookup_replays() {
        let d = built("old-block-using-directive-lookup", &[]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old = with_identity_component(&pch, "block using-directive lookup", None);
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(&path, &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            std::fs::write(&path, &old).unwrap();
            assert_eq!(note(&ok(&d, &args)), "not used: block using-directive lookup differs");
        }
    }

    /// WP-5584: a snapshot without the verdicts taken at the declarations of
    /// the prefix's variables would give them the answer of the end of the
    /// unit: it is refused, and the variables get clang's.
    #[test]
    fn old_static_init_verdicts_replay() {
        let d = built("old-static-init-verdicts", &[]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        for old in [None, Some("0")]
            .map(|policy| with_identity_component(&pch, "static initialization verdicts", policy))
        {
            for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
                let args = consume(flags);
                std::fs::write(&path, &pch).unwrap();
                assert_eq!(note(&ok(&d, &args)), USED);
                std::fs::write(&path, &old).unwrap();
                assert_eq!(note(&ok(&d, &args)), "not used: static initialization verdicts differ");
            }
        }
    }

    /// [class.compare.default]/1, WP-5557. A prefix can carry the value of a
    /// template's defaulted comparison, evaluated with the operators
    /// argument-dependent lookup alone finds.
    #[test]
    fn old_defaulted_comparison_lookup_replays() {
        let d = built("old-defaulted-comparison-lookup", &[]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old = with_identity_component(&pch, "defaulted comparison lookup", None);
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(&path, &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            std::fs::write(&path, &old).unwrap();
            assert_eq!(note(&ok(&d, &args)), "not used: defaulted comparison lookup differs");
        }
    }

    /// [basic.link]/8, WP-5751. A prefix can carry a friend without the
    /// earlier block-scope declaration of its function: the consumer replays,
    /// so the assembler name and the attributes of that declaration are kept.
    /// The old snapshot is the one of a header of the same length without the
    /// declaration, in the header's PCH. With the current policy it is used
    /// and gives the old answer, which shows that the policy alone refuses it.
    #[test]
    fn old_redeclaration_chain_policy_replays() {
        for (name, block, has) in [
            ("label", "int h(A) __asm__(\"lab\");", "@lab("),
            ("const", "__attribute__((const)) int h(A);", "memory(none)"),
            ("noreturn", "__attribute__((noreturn)) int h(A);", "noreturn"),
        ] {
            let d = scratch(&format!("old-chains-{name}"));
            std::fs::write(d.join("t.cpp"), "int g() { return h(S()); }\n").unwrap();
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                let build = |body: &str| {
                    std::fs::write(
                        d.join("h.h"),
                        format!(
                            "struct A {{}};\ninline void f() {{ {body} }}\n\
                             struct S : A {{ friend int h(A); }};\n"
                        ),
                    )
                    .unwrap();
                    let o = ok(
                        &d,
                        &["-std=c++20", compat, "-v", "-x", "c++-header", "h.h", "-o", "h.pch"],
                    );
                    assert_eq!(note(&o), "written", "{}", o.stderr);
                    std::fs::read(d.join("h.pch")).unwrap()
                };
                let without = build(&" ".repeat(block.len()));
                let pch = build(block);
                let snapshot = std::cell::RefCell::new(Vec::new());
                with_section(&without, |bytes| {
                    *snapshot.borrow_mut() = bytes.to_vec();
                    bytes.to_vec()
                });
                let linked_policy = with_section(&pch, |_| snapshot.borrow().clone());
                let old = with_identity_component(&linked_policy, "redeclaration chains", None);
                for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
                    for (file, why, kept) in [
                        (&pch, USED, true),
                        (&linked_policy, USED, false),
                        (&old, "not used: redeclaration chains differ", true),
                    ] {
                        std::fs::write(d.join("h.pch"), file).unwrap();
                        let mut args = vec!["-std=c++20", compat, "-v", "-include-pch", "h.pch"];
                        args.extend_from_slice(flags);
                        args.extend_from_slice(&["-S", "-emit-llvm", "t.cpp", "-o", "-"]);
                        let o = ok(&d, &args);
                        assert_eq!(note(&o), why, "{name} {compat} {flags:?}");
                        assert_eq!(
                            o.stdout.contains(has),
                            kept,
                            "{name} {compat} {flags:?} {why}:\n{}",
                            o.stdout
                        );
                    }
                }
            }
        }
    }

    /// [temp.inst]/11, WP-5852. A prefix can carry the uses of a default
    /// member initializer first instantiated inside another one: without
    /// the policy its variable was never queued, so nothing started it.
    #[test]
    fn old_default_initializer_uses_replay() {
        let d = scratch("old-default-initializer-uses");
        std::fs::write(
            d.join("h.h"),
            "int f();\n\
             template <class T> int v = f();\n\
             template <class T> struct G { int i = v<T>; };\n\
             struct S { G<int> a{}; };\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        ok(&d, &["-std=c++20", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let name = "default initializer uses";
        let old = with_identity_component(&pch, name, Some("0"));
        let missing = with_identity_component(&pch, name, None);
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            for (bytes, said) in [
                (&pch, USED),
                (&old, "not used: default initializer uses differ"),
                (&missing, "not used: default initializer uses differ"),
            ] {
                std::fs::write(&path, bytes).unwrap();
                let mut args = vec!["-std=c++20", "-S", "-emit-llvm", "-O0", "-o", "-", "-v"];
                args.extend(flags);
                args.extend(["-include-pch", "h.pch", "t.cpp"]);
                let o = ok(&d, &args);
                assert_eq!(note(&o), said);
                assert!(o.stdout.contains("@_Z1vIiE = "), "{}", o.stdout);
            }
        }
    }

    /// [stmt.if]/2, WP-5852: the uses that a chain of default member
    /// initializers holds back are stored once each, so a prefix whose chain
    /// a discarded statement uses first is no larger than one where it is
    /// used later. With every mention kept, 22 levels take 50 MB.
    #[test]
    fn held_back_default_initializer_uses_stay_small() {
        let d = scratch("held-back-default-initializer-uses");
        let size = |discarded: bool| {
            let first = if discarded { "if constexpr (false) S<22>{};" } else { "" };
            let text = format!(
                "template <int N> int f();\n\
                 template <int N> struct S {{ int a = S<N - 1>{{}}.a + f<N>(); }};\n\
                 template <> struct S<0> {{ int a = 0; }};\n\
                 inline int u() {{ {first} return S<22>{{}}.a; }}\n"
            );
            std::fs::write(d.join("h.h"), text).unwrap();
            ok(&d, &["-std=c++20", "-x", "c++-header", "h.h", "-o", "h.pch"]);
            std::fs::metadata(d.join("h.pch")).unwrap().len()
        };
        let (live, held) = (size(false), size(true));
        assert!(held < live + 64 * 1024, "{held} bytes, {live} without the discarded use");
    }

    /// [class.friend]/1, WP-5993. A PCH of a build that took a befriended
    /// member function for the class's own holds the wrong properties, layout
    /// and constants: it is replayed, and the consumer reads the right ones.
    #[test]
    fn old_befriended_member_functions_replay() {
        let d = scratch("old-befriended-member-functions");
        std::fs::write(
            d.join("h.h"),
            "struct M { virtual int m(); };\n\
             struct P { friend int M::m(); int i; };\n\
             inline constexpr int size_p = sizeof(P);\n",
        )
        .unwrap();
        std::fs::write(
            d.join("t.cpp"),
            "static_assert(size_p == sizeof(int) && sizeof(P) == sizeof(int));\n\
             static_assert(!__is_polymorphic(P));\n",
        )
        .unwrap();
        ok(&d, &["-std=c++20", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old = with_identity_component(&pch, "befriended member functions", None);
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(&path, &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            std::fs::write(&path, &old).unwrap();
            let replay = ok(&d, &args);
            assert_eq!(note(&replay), "not used: befriended member functions differ");
            assert!(replay.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replay.stderr);
        }
    }

    /// [basic.lookup.qual.general]/2-3, WP-5792. A snapshot of a kiln that
    /// kept the definition's answer has the same layout: the value of a
    /// constant whose member access has a qualifier, and a destructor call
    /// without its qualifier. The header changes after the build so that the
    /// snapshot holds the old answers and the replay gives the new ones.
    #[test]
    fn old_member_qualifier_lookup_replays() {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let d = scratch(&format!("old-member-qualifier-lookup-{}", &compat[15..]));
            let header = "template <int I> struct Lg { static constexpr int f() { return I; } };\n\
                 struct B1 { int *p; ~B1() { *p = 1; } };\n\
                 struct B2 { int *p; ~B2() { *p = 2; } };\n\
                 namespace N { using B = Lg<1>; using D = B1; }\n\
                 struct HN { struct N { using B = Lg<2>; using D = B2; }; };\n\
                 template <class T> constexpr int h() {\n\
                 struct L : T, Lg<1>, Lg<2> {}; L l{}; return l.N::B::f(); }\n\
                 constexpr int v = h<HN>();\n\
                 template <class T> void destroy(T *t) { t->N::D::~D(); }\n";
            std::fs::write(
                d.join("t.cpp"),
                "struct X : B1, B2, HN {};\nvoid use(X *x) { destroy(x); }\nint g = v;\n",
            )
            .unwrap();
            let old_answers =
                header.replace("using B = Lg<2>; using D = B2;", "using B = Lg<1>; using D = B1;");
            assert_ne!(old_answers, header);
            std::fs::write(d.join("h.h"), old_answers).unwrap();
            let write = [
                "-std=c++20",
                compat,
                "-fkiln-pch-snapshot",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ];
            ok(&d, &write);
            let pch = std::fs::read(d.join("h.pch")).unwrap();
            // The same size and time: the snapshot's file check sees no change.
            let time = std::fs::metadata(d.join("h.h")).unwrap().modified().unwrap();
            std::fs::write(d.join("h.h"), header).unwrap();
            let h = std::fs::File::options().write(true).open(d.join("h.h")).unwrap();
            h.set_modified(time).unwrap();
            let read = [
                "-std=c++20",
                compat,
                "-include-pch",
                "h.pch",
                "-v",
                "-Xclang",
                "-fno-validate-pch",
                "-S",
                "-emit-llvm",
                "t.cpp",
                "-o",
                "t.ll",
            ];
            let answers = || {
                let ir = std::fs::read_to_string(d.join("t.ll")).unwrap();
                [1, 2].map(|n| {
                    (
                        ir.contains(&format!("global i32 {n}")),
                        ir.contains(&format!("call void @_ZN2B{n}D")),
                    )
                })
            };
            assert_eq!(note(&ok(&d, &read)), USED);
            assert_eq!(answers(), [(true, true), (false, false)], "the snapshot's answers");
            for old in [None, Some("0")] {
                let old = with_identity_component(&pch, "member qualifier lookup", old);
                std::fs::write(d.join("h.pch"), old).unwrap();
                assert_eq!(note(&ok(&d, &read)), "not used: member qualifier lookup differs");
                assert_eq!(answers(), [(false, false), (true, true)], "{compat}");
            }
        }
    }

    /// WP-5906: the type table's index of entries that wait for their class
    /// is not stored. Loaded entries, new ones over the same classes made
    /// before and after they are complete, and classes filled while another
    /// one is, have the layouts and members they have in the text.
    #[test]
    fn waiting_type_entries_after_restore() {
        let d = scratch("waiting_type_entries");
        std::fs::write(
            d.join("h.h"),
            r"#pragma once
struct S; struct Never; struct Inner; struct Outer; enum E : char;
constexpr S (*s2)[2] = nullptr;
constexpr S (*s23)[2][3] = nullptr;
constexpr Never (*never)[2] = nullptr;
constexpr Outer (*outers)[2] = nullptr;
constexpr E (*es)[4] = nullptr;
static_assert(!s2 && !s23 && !never && !outers && !es);
struct Early { Early (*kids)[2]; mutable int hits; int k; };
constexpr Early early{nullptr, 0, 1};
static_assert(early.k == 1);
",
        )
        .unwrap();
        std::fs::write(
            d.join("t.cpp"),
            r"
constexpr S (*s5)[5] = nullptr;
constexpr S (*s235)[5][2][3] = nullptr;
static_assert(!s5 && !s235 && !s2);
struct alignas(16) S { S (*self)[2]; long a; mutable int m; };
struct Inner { Outer (*up)[2]; mutable int hits; int k; };
struct Outer { Inner in[2]; long l; };
enum E : char { A, B };
template <unsigned long> struct Num;
Num<sizeof(S[2])> *n1; Num<sizeof(S[2][3])> *n2; Num<sizeof(S[5])> *n3; Num<sizeof(S[5][2][3])> *n4;
static_assert(sizeof(S[2]) == 64 && sizeof(S[2][3]) == 192 && alignof(S[2][3]) == 16);
static_assert(sizeof(S[5]) == 160 && sizeof(S[5][2][3]) == 960 && sizeof(E[4]) == 4);
constexpr S sv[2][3] = {{{nullptr, 1, 2}, {nullptr, 3, 4}}, {{nullptr, 5, 6}, {nullptr, 7, 8}}};
static_assert(sv[1][1].a == 7);
constexpr Outer ov[2] = {{{{nullptr, 0, 3}, {nullptr, 0, 4}}, 5}, {{{nullptr, 0, 6}, {nullptr, 0, 7}}, 8}};
static_assert(ov[1].in[1].k == 7 && ov[1].l == 8 && sizeof(Outer[2]) == 80);
constexpr Early ev[2] = {{nullptr, 0, 2}, {nullptr, 0, 3}};
static_assert(ev[1].k == 3);
int loads() { return sv[1][1].m + ov[1].in[1].hits + ev[1].hits; }
int folds() { return sv[1][1].a + ov[1].in[1].k + ev[1].k; }
",
        )
        .unwrap();
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let base = ["-std=c++20", level, "-O0", "-S", "-emit-llvm", "-o", "-"];
            let text = ok(&d, &[&base[..], &["-include", "h.h", "t.cpp"]].concat()).stdout;
            ok(&d, &["-std=c++20", level, "-x", "c++-header", "h.h", "-o", "h.pch"]);
            let loaded = ok(&d, &[&base[..], &["-include-pch", "h.pch", "-v", "t.cpp"]].concat());
            assert_eq!(note(&loaded), USED, "{}", loaded.stderr);
            assert_eq!(loaded.stdout, text, "{level}");
            let mutable = "constexpr int no = MEMBER;\n";
            for member in ["sv[1][1].m", "ov[1].in[1].hits", "ev[1].hits"] {
                let main = std::fs::read_to_string(d.join("t.cpp")).unwrap();
                std::fs::write(d.join("e.cpp"), main + &mutable.replace("MEMBER", member)).unwrap();
                let args = ["-std=c++20", level, "-fsyntax-only", "-include-pch", "h.pch", "e.cpp"];
                let o = kiln(&d, &args);
                assert_eq!(o.code, 1, "{level} {member}");
                assert!(o.stderr.contains("read of mutable member"), "{member}: {}", o.stderr);
            }
        }
    }

    /// [EXT] `aligned` on the definition of an opaque enumeration, WP-5906
    /// (spec/sema.md §4.2): the definition's alignment holds from there on.
    /// The warning about an earlier use of the other alignment belongs to one
    /// parse: a use inside a snapshot or a declaration image is not known,
    /// and the same text warns. This pins that silent case.
    #[test]
    fn opaque_enum_alignment_used_in_prefix() {
        let d = scratch("opaque_enum_alignment");
        std::fs::write(
            d.join("h.h"),
            "enum U : char;\nstruct HU { char c; U e; };\n\
             inline constexpr unsigned long used = alignof(U) * 10 + sizeof(HU);\nenum N : char;\n",
        )
        .unwrap();
        let after = "static_assert(used == 12);\n\
                     enum __attribute__((aligned(8))) U : char { A };\n\
                     static_assert(alignof(U) == 8 && sizeof(HU) == 2);\n\
                     struct Later { char c; U e; };\nstatic_assert(sizeof(Later) == 16);\n";
        std::fs::write(d.join("t.cpp"), after).unwrap();
        // Declared in the prefix, used after it: known.
        let known = format!(
            "{after}static_assert(alignof(N) == 1);\n\
             enum __attribute__((aligned(4))) N : char {{ B }};\nstatic_assert(alignof(N) == 4);\n"
        );
        std::fs::write(d.join("n.cpp"), known).unwrap();
        std::fs::write(
            d.join("m.cppm"),
            "export module m;\nextern \"C++\" {\nexport enum U : char;\n\
             export struct HU { char c; U e; };\n\
             export inline constexpr unsigned long used = alignof(U) * 10 + sizeof(HU);\n}\n",
        )
        .unwrap();
        for hu in [2, 16] {
            let user = after.replace("sizeof(HU) == 2", &format!("sizeof(HU) == {hu}"));
            std::fs::write(d.join(format!("u{hu}.cpp")), format!("import m;\n{user}")).unwrap();
        }
        let warned = |o: &Out, name: &str| {
            let n = o.stderr.matches("-Wenum-alignment-changed").count();
            assert_eq!(n, o.stderr.matches(&format!("definition of '{name}' changes")).count());
            n
        };
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let base = ["-std=c++20", level, "-fsyntax-only"];
            let text = ok(&d, &[&base[..], &["-include", "h.h", "t.cpp"]].concat());
            assert_eq!(warned(&text, "U"), 1, "{level}: {}", text.stderr);
            ok(&d, &["-std=c++20", level, "-x", "c++-header", "h.h", "-o", "h.pch"]);
            let pch = [&base[..], &["-include-pch", "h.pch", "-v"]].concat();
            let silent = ok(&d, &[&pch[..], &["t.cpp"]].concat());
            assert_eq!(note(&silent), USED, "{}", silent.stderr);
            assert_eq!(warned(&silent, "U"), 0, "{level}: {}", silent.stderr);
            let later = ok(&d, &[&pch[..], &["n.cpp"]].concat());
            assert_eq!(note(&later), USED, "{}", later.stderr);
            assert_eq!(warned(&later, "N"), 1, "{level}: {}", later.stderr);
            // Replayed from its text the unit's use is known; from its
            // declaration image it is not. Kind 1 lays `HU` out with the
            // text; the others when the importer asks, after the definition
            // (as clang).
            for (kind, user, n) in [
                ("-fkiln-bmi-kind=1", "u2.cpp", 1),
                ("-fkiln-bmi-kind=2", "u16.cpp", 1),
                ("-fkiln-bmi-image", "u16.cpp", 0),
            ] {
                ok(&d, &["-std=c++20", level, kind, "--precompile", "m.cppm", "-o", "m.pcm"]);
                let args = [&base[..], &[kind, "-fmodule-file=m=m.pcm", user]].concat();
                let import = ok(&d, &args);
                assert_eq!(warned(&import, "U"), n, "{level} {kind}: {}", import.stderr);
            }
        }
    }

    /// [expr.alignof], [class.union.general]/2, WP-5906: a prefix carries the
    /// value of an `alignof` and `alignas` operand written before the
    /// definition of an opaque enumeration, and the active members of the
    /// unions of an array. The program is the one compiled from the text.
    #[test]
    fn alignof_before_definition_and_arrays_of_unions() {
        let d = scratch("alignof_before_definition");
        std::fs::write(
            d.join("h.h"),
            r"enum E : char;
int plain() { return alignof(E); }
inline int in_inline() { return alignof(E[2]); }
inline int of_expression(E &e) { return __alignof__(e); }
template <class T> int in_template() { return alignof(E) + sizeof(T); }
template <class T> int of_parameter() { return alignof(T); }
struct Aligned { char a; alignas(E) char b; };
union U { int i; char c; };
constexpr U letter(char c) { U u{0}; u.c = c; return u; }
constexpr U table[3] = {{1}, letter('b'), {3}};
constexpr U grid[2][2] = {{{1}, letter('c')}, {letter('d'), {4}}};
constexpr int read(const U (&t)[3]) { auto [p, q, r] = t; return p.i + (q.c == 'b') + r.i; }
constexpr U (*huge)[1L << 40] = nullptr;
",
        )
        .unwrap();
        std::fs::write(
            d.join("t.cpp"),
            r"enum __attribute__((aligned(8))) E : char { X };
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
            let base = ["-std=c++20", level, "-o", "t"];
            ok(&d, &[&base[..], &["-include", "h.h", "t.cpp"]].concat());
            assert!(Command::new(d.join("t")).status().unwrap().success(), "{level} text");
            ok(&d, &["-std=c++20", level, "-x", "c++-header", "h.h", "-o", "h.pch"]);
            let o = ok(&d, &[&base[..], &["-include-pch", "h.pch", "-v", "t.cpp"]].concat());
            assert_eq!(note(&o), USED, "{}", o.stderr);
            assert!(Command::new(d.join("t")).status().unwrap().success(), "{level} snapshot");
        }
    }

    /// [expr.sizeof], [expr.alignof], C17 6.5.3.4, WP-5906. A prefix can carry
    /// the size 0 of an array whose element was completed after its first use
    /// and the alignment 1 of `T[]`, in C++ and in C.
    #[test]
    fn old_array_and_atomic_layouts_replay() {
        for std in ["-std=c++20", "-std=c17"] {
            let cxx = std == "-std=c++20";
            let (header, main) = if cxx { ("c++-header", "c++") } else { ("c-header", "c") };
            let d = scratch(if cxx { "old-array-layouts" } else { "old-array-layouts-c" });
            std::fs::write(d.join("h.h"), "enum { bound = _Alignof(long[]) };\n").unwrap();
            std::fs::write(d.join("t.src"), "int x[bound == _Alignof(long) ? 1 : -1];\n").unwrap();
            ok(&d, &[std, "-x", header, "h.h", "-o", "h.pch"]);
            let path = d.join("h.pch");
            let pch = std::fs::read(&path).unwrap();
            // Policy 1 rounded up the size of an array of an enumeration
            // aligned later in `offsetof` (WP-6345).
            let layouts = "array and atomic type layouts";
            let old = with_identity_component(&pch, layouts, None);
            let earlier = with_identity_component(&pch, layouts, Some("1"));
            for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
                let mut args = vec![std, "-v", "-include-pch", "h.pch", "-fsyntax-only"];
                args.extend_from_slice(flags);
                args.extend_from_slice(&["-x", main, "t.src"]);
                std::fs::write(&path, &pch).unwrap();
                assert_eq!(note(&ok(&d, &args)), USED, "{std}");
                for old in [&old, &earlier] {
                    std::fs::write(&path, old).unwrap();
                    let why = "not used: array and atomic type layouts differ";
                    assert_eq!(note(&ok(&d, &args)), why, "{std}");
                }
            }
        }
    }

    /// [class.temporary]/4, WP-5995. An inline function, a default argument
    /// or a default member initializer in an older prefix destroys the
    /// object of `Y{Y{}}` twice. A snapshot without the component (every
    /// one before WP-5995) is not used.
    #[test]
    fn old_result_object_binding_replays() {
        let d = built("old-result-object-binding", &[]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old = with_identity_component(&pch, "temporary result object binding", None);
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(&path, &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            std::fs::write(&path, &old).unwrap();
            assert_eq!(note(&ok(&d, &args)), "not used: temporary result object binding differs");
        }
    }

    /// WP-4670 PR4 (L2): snapshots from older attempt-evidence policies
    /// (missing, policy 0, 1, 2, or 3 before WP-4981) replay even with
    /// `-fno-validate-pch`.
    #[test]
    fn old_attempt_evidence_policy_replays() {
        let d = scratch("old-attempt-evidence");
        std::fs::write(
            d.join("h.h"),
            "template<class T> typename T::missing f(T);\n\
             long f(...);\n\
             struct X {};\n\
             inline long v = f(X{});\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        let written = "-fkiln-written-ref-keys";
        ok(&d, &["-std=c++20", written, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let missing = with_identity_component(&pch, "written-reference attempt evidence", None);
        let policy0 =
            with_identity_component(&pch, "written-reference attempt evidence", Some("0"));
        let policy1 =
            with_identity_component(&pch, "written-reference attempt evidence", Some("1"));
        let policy2 =
            with_identity_component(&pch, "written-reference attempt evidence", Some("2"));
        let policy3 =
            with_identity_component(&pch, "written-reference attempt evidence", Some("3"));
        for (bytes, why) in [
            (&pch, USED),
            (&missing, "not used: written-reference attempt evidence differs"),
            (&policy0, "not used: written-reference attempt evidence differs"),
            (&policy1, "not used: written-reference attempt evidence differs"),
            (&policy2, "not used: written-reference attempt evidence differs"),
            (&policy3, "not used: written-reference attempt evidence differs"),
        ] {
            std::fs::write(d.join("h.pch"), bytes).unwrap();
            let o = ok(
                &d,
                &consume(&["-Xclang", "-fno-validate-pch", written, "-fkiln-dump-written-refs"]),
            );
            assert_eq!(note(&o), why);
            assert!(
                o.stdout.lines().any(|l| l.starts_with("keys  key=deduce:f(")
                    && l.ends_with(" failed parameter-only=1 cert=1")),
                "{}",
                o.stdout
            );
        }
    }

    /// WP-5693: a snapshot from before the comparison of key spellings by
    /// identity can lack the `order_dependent` flag, and replays even with
    /// `-fno-validate-pch`.
    #[test]
    fn old_spelling_comparison_policy_replays() {
        let d = scratch("old-spelling-comparison");
        std::fs::write(
            d.join("h.h"),
            "template <int N> struct c { };\n\
             template <class T> struct d { };\n\
             template <class T, class V = d<T>> struct w { };\n\
             template <class T> using pw = w<T>;\n\
             template <class... U, class X = pw<c<sizeof...(U)>>> X p(U...);\n\
             template <class L, class... U, class X = pw<c<sizeof...(U)>>> X q(L, U...);\n\
             using t1 = decltype(p(1, 2));\n\
             using t2 = decltype(q(1, 2, 3));\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        let written = "-fkiln-written-ref-keys";
        ok(&d, &["-std=c++20", written, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let name = "written-reference spelling comparison";
        let why = "not used: written-reference spelling comparison differs";
        for (bytes, why) in [
            (pch.clone(), USED),
            (with_identity_component(&pch, name, None), why),
            (with_identity_component(&pch, name, Some("0")), why),
        ] {
            std::fs::write(d.join("h.pch"), bytes).unwrap();
            let dump = "-fkiln-dump-written-ref-spellings";
            let o = ok(&d, &consume(&["-Xclang", "-fno-validate-pch", written, dump]));
            assert_eq!(note(&o), why);
            let marked = |l: &str| l.contains("key=alias:pw@") && l.contains(" order-dependent ");
            assert!(o.stdout.lines().any(marked), "{}", o.stdout);
        }
    }

    /// WP-5838: an older producer's accounts do not hold the charge of a bare
    /// missing place, so its prefix is replayed, even with
    /// `-fno-validate-pch`.
    #[test]
    fn old_unplaced_key_charges_replay() {
        let d = scratch("old-unplaced-key-charges");
        std::fs::write(
            d.join("h.h"),
            "template<class T> struct F;\n\
             template<class R> struct F<R()> { int x; };\n\
             inline void g(F<void()> *p) { ++p; }\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        let written = "-fkiln-written-ref-keys";
        let omit = "-fkiln-omit-completion-places-for-testing";
        let census = "-fkiln-dump-written-ref-census";
        // Without the option the `++` holds the choice (WP-5819).
        let o = ok(&d, &["-std=c++20", written, census, "-fsyntax-only", "-x", "c++", "h.h"]);
        assert!(!o.stdout.contains("census-place-incomplete unplaced"), "{}", o.stdout);
        assert!(
            o.stdout.lines().any(|l| l.starts_with("census kind=partial ")
                && l.contains(" unaccounted=0 ")
                && l.contains(" certified=1")),
            "{}",
            o.stdout
        );
        ok(&d, &["-std=c++20", written, omit, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let name = "written-reference unplaced key charges";
        let why = "not used: written-reference unplaced key charges differ";
        for (bytes, why) in [
            (pch.clone(), USED),
            (with_identity_component(&pch, name, None), why),
            (with_identity_component(&pch, name, Some("0")), why),
        ] {
            std::fs::write(d.join("h.pch"), bytes).unwrap();
            let args = ["-Xclang", "-fno-validate-pch", written, omit, census];
            let o = ok(&d, &consume(&args));
            assert_eq!(note(&o), why);
            assert!(o.stdout.contains("census-place-incomplete unplaced 1\n"), "{}", o.stdout);
            assert!(
                o.stdout.lines().any(|l| l.starts_with("census kind=partial ")
                    && l.contains(" unaccounted=1 ")),
                "{}",
                o.stdout
            );
        }
    }

    /// WP-5819: a producer with policy `1` (WP-5838) has no place for the
    /// completion of `++p`, so its prefix is replayed, even with
    /// `-fno-validate-pch`. The testing option writes such keys: without its
    /// component and with the current policy, they are what is read.
    #[test]
    fn unplaced_completions_of_an_older_policy_replay() {
        let d = scratch("unplaced-completions-older-policy");
        std::fs::write(
            d.join("h.h"),
            "template<class T> struct F;\n\
             template<class R> struct F<R()> { int x; };\n\
             inline void g(F<void()> *p) { ++p; }\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        let written = "-fkiln-written-ref-keys";
        let omit = "-fkiln-omit-completion-places-for-testing";
        ok(&d, &["-std=c++20", written, omit, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let old = with_identity_component(&pch, "written-reference completion places", None);
        let name = "written-reference unplaced key charges";
        for (value, why, placed) in [
            ("3", USED, false),
            ("2", "not used: written-reference unplaced key charges differ", true),
            ("1", "not used: written-reference unplaced key charges differ", true),
        ] {
            let bytes = with_identity_component(&old, name, Some(value));
            std::fs::write(d.join("h.pch"), bytes).unwrap();
            for validate in [&[][..], &["-Xclang", "-fno-validate-pch"]] {
                let census = [validate, &[written, "-fkiln-dump-written-ref-census"]].concat();
                let o = ok(&d, &consume(&census));
                assert_eq!(note(&o), why);
                let bare = o.stdout.contains("census-place-incomplete unplaced 1\n");
                assert_eq!(bare, !placed, "{}", o.stdout);
                if placed {
                    let dump = [validate, &[written, "-fkiln-dump-written-refs"]].concat();
                    let o = ok(&d, &consume(&dump));
                    assert_eq!(note(&o), why);
                    assert!(o.stdout.contains("place=tokenless:type-query@"), "{}", o.stdout);
                }
            }
        }
    }

    /// WP-4626: carry the deferred lookup and replay an old producer's prefix.
    #[test]
    fn dependent_type_member_pattern_in_pch() {
        let d = scratch("dependent-type-member");
        std::fs::write(
            d.join("h.h"),
            "template<class T> constexpr int value = decltype(T{})::member;\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        let written = "-fkiln-written-ref-keys";
        ok(&d, &["-std=c++20", written, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let old = with_identity_component(&pch, "written-reference dependent lookup", None);
        for (bytes, why) in
            [(&pch, USED), (&old, "not used: written-reference dependent lookup differs")]
        {
            std::fs::write(d.join("h.pch"), bytes).unwrap();
            let o = ok(
                &d,
                &consume(&["-Xclang", "-fno-validate-pch", written, "-fkiln-dump-written-refs"]),
            );
            assert_eq!(note(&o), why);
            assert!(
                o.stdout.lines().any(|line| line.contains("'member' -> (dependent)")
                    && line.contains("dep-lookup=type-member")),
                "{}",
                o.stdout
            );
        }
    }

    /// WP-5613: the keys of a snapshot of an earlier producer do not count a
    /// name that has no row. It is replayed, with and without keys, and the
    /// name in a reflect-expression has its rows (WP-5560).
    #[test]
    fn old_written_reference_misses_replay() {
        let d = scratch("old-written-misses");
        std::fs::write(
            d.join("h.h"),
            "struct S { int size; };\n\
             template<class T, class = void> struct P { static constexpr int v = 0; };\n\
             template<class T> struct P<T, decltype((void)^^T::size)> {\n\
             \x20 static constexpr int v = 1;\n};\n\
             template<class T> consteval bool whole() { return ^^T::size == ^^S::size; }\n\
             static_assert(P<S>::v == 1 && whole<S>());\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        for written in ["-fkiln-written-refs", "-fkiln-written-ref-keys"] {
            let on = ["-std=c++26", "-freflection", written];
            ok(&d, &[&on[..], &["-x", "c++-header", "h.h", "-o", "h.pch"]].concat());
            let pch = std::fs::read(d.join("h.pch")).unwrap();
            let old = |value| with_identity_component(&pch, "written-reference misses", value);
            let differs = "not used: written-reference misses differ";
            for (bytes, why) in [(&pch, USED), (&old(None), differs), (&old(Some("0")), differs)] {
                std::fs::write(d.join("h.pch"), bytes).unwrap();
                let dump = ["-Xclang", "-fno-validate-pch", "-fkiln-dump-written-refs"];
                let o = ok(&d, &consume(&[&on[..], &dump].concat()));
                assert_eq!(note(&o), why);
                let has = |start: &str, end: &str| {
                    o.stdout.lines().any(|l| l.starts_with(start) && l.ends_with(end))
                };
                assert!(!o.stdout.contains("spec-miss  "), "{}", o.stdout);
                assert!(has("h.h:6:", " 'size' -> S::size@h.h:1:16 spec=whole<S>@h.h:6:34"));
                assert_eq!(
                    has("keys  key=partial:P@h.h:3:26<S, void> ", " unaccounted=0 cert=1"),
                    written == "-fkiln-written-ref-keys",
                    "{}",
                    o.stdout
                );
            }
        }
    }

    /// WP-4637: old C++ snapshots can omit a member-template default's origin
    /// even when the schema and the producer record match.
    #[test]
    fn old_member_template_default_origins_replay() {
        let d = scratch("old-member-template-default-origins");
        std::fs::write(
            d.join("h.h"),
            "template<class T> struct S { template<class U, class = U> void f(U) {} };\n\
             extern template struct S<int>;\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        let producer =
            ["-std=c++20", "-isystem", "sys", "-v", "-x", "c++-header", "h.h", "-o", "h.pch"];
        assert_eq!(note(&ok(&d, &producer)), "written");
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old = with_identity_component(&pch, "member template default origins", None);
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(&path, &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            std::fs::write(&path, &old).unwrap();
            let replay = ok(&d, &args);
            assert_eq!(note(&replay), "not used: member template default origins differ");
            assert!(replay.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replay.stderr);
        }
    }

    /// WP-4646: this producer evidence is required before an old C++ AST
    /// can supply partial argument boundaries or any instantiation sites.
    #[test]
    fn old_partial_argument_ranges_replay() {
        let d = built("old-partial-argument-ranges", &[]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old_versions = [None, Some("0")].map(|policy| {
            with_identity_component(&pch, "partial specialization argument ranges", policy)
        });
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(&path, &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            for old in &old_versions {
                std::fs::write(&path, old).unwrap();
                let replay = ok(&d, &args);
                assert_eq!(
                    note(&replay),
                    "not used: partial specialization argument ranges differ"
                );
                assert!(replay.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replay.stderr);
            }
        }
    }

    /// WP-4651: an old snapshot can carry a key for each redeclaration's
    /// copy of one default, even with the same layout. Policy 1 also predates definition-time keys.
    #[test]
    fn old_default_argument_key_origins_replay() {
        let d = built("old-default-argument-key-origins", &[]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old = [
            with_identity_component(&pch, "default argument key origins", None),
            with_identity_component(&pch, "default argument key origins", Some("1")),
            with_identity_component(&pch, "default argument key origins", Some("2")),
            with_identity_component(&pch, "default argument key origins", Some("3")),
        ];
        for flags in [&[][..], &["-Xclang", "-fno-validate-pch"][..]] {
            let args = consume(flags);
            std::fs::write(&path, &pch).unwrap();
            assert_eq!(note(&ok(&d, &args)), USED);
            for old in &old {
                std::fs::write(&path, old).unwrap();
                assert_eq!(note(&ok(&d, &args)), "not used: default argument key origins differ");
            }
        }
    }

    /// [temp.alias]/2, WP-4657. A prefix with an older coverage policy
    /// may contain silent member alias keys, even with the same layout.
    #[test]
    fn old_member_alias_key_policy_replays() {
        let d = scratch("old-member-alias-keys");
        std::fs::write(
            d.join("h.h"),
            include_str!(
                "../../../tests/conformance/written_refs/member-alias-dependent-typedef.cpp"
            ),
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        let keys = "-fkiln-written-ref-keys";
        ok(&d, &["-std=c++20", keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let args = consume(&["-Xclang", "-fno-validate-pch", keys, "-fkiln-dump-written-refs"]);
        let restored = ok(&d, &args);
        assert_eq!(note(&restored), USED);
        for policy in [None, Some("1"), Some("2"), Some("3")] {
            let old = with_identity_component(&pch, "written-reference member alias keys", policy);
            std::fs::write(d.join("h.pch"), old).unwrap();
            let replayed = ok(&d, &args);
            assert_eq!(note(&replayed), "not used: written-reference member alias keys differ");
            assert_eq!(restored.stdout, replayed.stdout);
        }
        assert_eq!(
            restored
                .stdout
                .lines()
                .filter(|line| line.starts_with("keys  key=alias:")
                    && line.contains("rows=1 unaccounted=0"))
                .count(),
            10,
        );
    }

    /// WP-4658: a snapshot without the alias coverage policy can omit
    /// marks for its definition-time bindings.
    #[test]
    fn old_dependent_alias_coverage_replays() {
        let d = built("old-dependent-alias-coverage", &[]);
        let path = d.join("h.pch");
        let pch = std::fs::read(&path).unwrap();
        let old = with_identity_component(&pch, "dependent alias coverage marks", None);
        std::fs::write(&path, old).unwrap();
        assert_eq!(
            note(&ok(&d, &consume(&["-Xclang", "-fno-validate-pch"]))),
            "not used: dependent alias coverage marks differ"
        );
    }

    /// WP-4696, WP-4712, WP-4986: an older satisfaction-key policy can carry
    /// misses that policy 13 accounts for (pure dependent values and bases,
    /// `BaseClause` substitution keys) even when the layout and schema match.
    /// One of policy 14 can certify a key whose constraint has a trait that
    /// completes a specialization (`sat:Fo<int>`): policy 15 counts that
    /// (WP-5645).
    #[test]
    fn old_satisfaction_key_policy_replays() {
        let d = scratch("old-satisfaction-key-policy");
        let header = concat!(
            include_str!("../../../tests/conformance/written_refs/subst-pure-dependent-values.cpp"),
            "template<class T> struct Y { T t; };\n\
             template<class T> concept C = sizeof(T) > 0;\n\
             template<class T> concept Fo = C<T> && !__is_empty(Y<T>);\n\
             inline constexpr bool q = Fo<int>;\n"
        );
        std::fs::write(d.join("h.h"), header).unwrap();
        std::fs::write(d.join("t.cpp"), "").unwrap();
        let keys = "-fkiln-written-ref-keys";
        ok(&d, &["-std=c++20", keys, "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let current =
            with_identity_component(&pch, "written-reference satisfaction keys", Some("15"));
        let old_versions = [None, Some("12"), Some("13"), Some("14")].map(|policy| {
            with_identity_component(&pch, "written-reference satisfaction keys", policy)
        });
        for flags in [
            [keys, "-fkiln-dump-written-refs"].as_slice(),
            &["-Xclang", "-fno-validate-pch", keys, "-fkiln-dump-written-refs"],
        ] {
            let args = consume(flags);
            std::fs::write(d.join("h.pch"), &current).unwrap();
            let restored = ok(&d, &args);
            assert_eq!(note(&restored), USED);
            for old in &old_versions {
                std::fs::write(d.join("h.pch"), old).unwrap();
                let replayed = ok(&d, &args);
                assert_eq!(note(&replayed), "not used: written-reference satisfaction keys differ");
                assert!(replayed.stderr.contains("[-Wpch-snapshot-unused]"), "{}", replayed.stderr);
                let mut fo = replayed.stdout.lines().filter(|l| l.contains("key=sat:Fo@"));
                let key = fo.find(|l| l.contains("<int> rows="));
                let key = key.unwrap_or_else(|| panic!("{}", replayed.stdout));
                assert!(key.contains(" unaccounted=1 ") && key.ends_with(" cert=0"), "{key}");
                assert_eq!(restored.stdout, replayed.stdout);
            }
        }
    }

    /// WP-4107: a delayed member exception spec and a lambda declarator's
    /// exception spec share the corresponding body's numbering stream.
    #[test]
    fn noexcept_closure_numbering_survives_snapshot() {
        let d = scratch("noexcept-closure-numbering");
        std::fs::write(
            d.join("h.h"),
            "inline auto outer = []() noexcept(noexcept([]{}())) { return [] { return 47; }; };\n\
             inline int consume(decltype(outer()) c) { return c(); }\n\
             struct Header {\n\
               auto make() noexcept(noexcept([]{}())) { return [] { return 53; }; }\n\
             };\n\
             inline int consume_member(decltype(Header{}.make()) c) { return c(); }\n",
        )
        .unwrap();
        std::fs::write(
            d.join("t.cpp"),
            "int entry() { return consume(outer()) + consume_member(Header{}.make()); }\n",
        )
        .unwrap();
        for target in ["--target=aarch64-unknown-linux-gnu", "--target=x86_64-unknown-linux-gnu"] {
            let base = [target, "-std=c++26", "-fclang-compat=19"];
            let produce = [base.as_slice(), &["-x", "c++-header", "-v", "h.h", "-o", "h.pch"]];
            assert_eq!(note(&ok(&d, &produce.concat())), "written");
            let emit = &["-include-pch", "h.pch", "-S", "-emit-llvm", "-v", "t.cpp", "-o", "-"];
            let restored = ok(&d, &[base.as_slice(), emit].concat());
            assert_eq!(note(&restored), USED);
            let replay = ok(&d, &[base.as_slice(), &["-fno-kiln-pch-snapshot"], emit].concat());
            assert_eq!(restored.stdout, replay.stdout);
            assert!(restored.stdout.contains("@_Z7consumeZNK5outerMUlvE_clEvEUlvE0_("));
            assert!(restored.stdout.contains("@_Z14consume_memberZN6Header4makeEvEUlvE0_("));
        }
    }

    /// WP-4050: the specialization's body takes a number in the prefix,
    /// and its inherited default takes the next one after restore.
    #[test]
    fn specialized_member_closure_numbering_continues_after_restore() {
        let d = scratch("specialized-member-closure-numbering");
        let header = include_str!(
            "../../../tests/codegen/Inputs/lambda_specialized_member_default_arg_pch.h"
        );
        std::fs::write(d.join("h.h"), header).unwrap();
        std::fs::write(d.join("t.cpp"), "int use() { return C<int>{}.f(); }\n").unwrap();
        for target in ["--target=aarch64-unknown-linux-gnu", "--target=x86_64-unknown-linux-gnu"] {
            let base = [target, "-std=c++20", "-fclang-compat=19"];
            let produce = [base.as_slice(), &["-x", "c++-header", "-v", "h.h", "-o", "h.pch"]];
            assert_eq!(note(&ok(&d, &produce.concat())), "written");
            let emit = &["-include-pch", "h.pch", "-S", "-emit-llvm", "-v", "t.cpp", "-o", "-"];
            let restored = ok(&d, &[base.as_slice(), emit].concat());
            assert_eq!(note(&restored), USED);
            let replay = ok(&d, &[base.as_slice(), &["-fno-kiln-pch-snapshot"], emit].concat());
            assert_eq!(restored.stdout, replay.stdout);
            for symbol in ["_ZZN1CIiE1fEiENKUlvE_clEv", "_ZZN1CIiE1fEiENKUlvE0_clEv"] {
                assert!(
                    restored
                        .stdout
                        .lines()
                        .any(|line| line.starts_with("define") && line.contains(symbol)),
                    "{target}: missing definition of {symbol}\n{}",
                    restored.stdout
                );
            }
        }
    }

    /// `pch` with its record text's lines rewritten by `edit` (a line it
    /// maps to `None` is kept) and the `end` checksum written again; the
    /// section block after the text is kept.
    fn with_record_line(pch: &[u8], edit: impl Fn(&str) -> Option<String>) -> Vec<u8> {
        let at = pch.windows(5).position(|w| w == b"\nend ").unwrap();
        let text_end = at + 1 + pch[at + 1..].iter().position(|&b| b == b'\n').unwrap() + 1;
        let text = std::str::from_utf8(&pch[..=at]).unwrap();
        let mut out = String::new();
        for line in text.lines() {
            out.push_str(&edit(line).unwrap_or_else(|| line.to_owned()));
            out.push('\n');
        }
        let sum = bmi::checksum(out.as_bytes());
        let _ = writeln!(out, "end {sum:016x}");
        let mut bytes = out.into_bytes();
        bytes.extend_from_slice(&pch[text_end..]);
        bytes
    }

    /// A file name, the edit that gives a snapshot section format version
    /// `v`, and why this kiln does not use it.
    fn other_format(v: u32) -> (String, Box<Edit>, String) {
        let edit = move |b: &[u8]| [&b[..8], &v.to_le_bytes()[..], &b[12..]].concat();
        let why = format!("its section has format version {v}, expected {}", format_version());
        (format!("v{v}.pch"), Box::new(edit), why)
    }

    /// WP-5603: snapshots before version 369 hold the tree of a failed root
    /// slot. One is refused by its number, with the ordinary warning, and
    /// the replayed header gives the roots of a textual include.
    #[test]
    fn a_snapshot_with_the_earlier_failed_roots_is_replayed() {
        let d = scratch("wp5603-earlier-roots");
        std::fs::write(
            d.join("h.h"),
            "struct Pub { using type = void; };\n\
             class Prv { using type = void; };\n\
             template <class T> struct Ok { using type = T; };\n\
             template <class T, class = void, class = int> struct N {};\n\
             template <class T> struct N<T, typename T::type, typename Ok<int>::type> {};\n\
             N<Prv> b;\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "int x;\n").unwrap();
        let base = ["-std=c++20", "-fkiln-written-ref-keys", "-v"];
        let built = ok(&d, &[&base[..], &["-x", "c++-header", "h.h", "-o", "h.pch"]].concat());
        assert_eq!(note(&built), "written", "{}", built.stderr);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let old = with_section(&pch, |b| [&b[..8], &353u32.to_le_bytes()[..], &b[12..]].concat());
        std::fs::write(d.join("v353.pch"), old).unwrap();

        let roots = |include: &[&str]| {
            let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", "t.cpp"];
            let o = ok(&d, &[&base[..], include, &dump].concat());
            let lines: Vec<String> = o
                .stdout
                .lines()
                .filter_map(|l| l.split_once("<Prv, void, int> root"))
                .map(|(_, slot)| slot.to_owned())
                .collect();
            (o, lines)
        };
        let want = ["[0]=Prv", "[1]=failed", "[2]=typename Ok<int>::type"];
        assert_eq!(roots(&["-include", "h.h"]).1, want);
        let (used, lines) = roots(&["-include-pch", "h.pch"]);
        assert_eq!(note(&used), USED, "{}", used.stderr);
        assert_eq!(lines, want);
        let (replayed, lines) = roots(&["-include-pch", "v353.pch"]);
        let why = format!("its section has format version 353, expected {}", format_version());
        assert_eq!(note(&replayed), format!("not used: {why}"), "{}", replayed.stderr);
        assert!(
            replayed.stderr.contains(&format!(
                "warning: precompiled header 'v353.pch' was built with a different configuration \
                 ({why}); the header is processed again [-Wpch-snapshot-unused]"
            )),
            "{}",
            replayed.stderr
        );
        assert_eq!(lines, want);
    }

    /// WP-5560: a snapshot of format 400 or before says nothing of the
    /// operands of `^^` (400 is the last one written without them). It is
    /// refused, and the header processed again has their entries.
    #[test]
    fn snapshot_without_reflection_operands_is_refused() {
        let d = scratch("snapshot-operands");
        std::fs::write(d.join("h.h"), "int f();\nextern int hf[sizeof(^^f)];\n").unwrap();
        std::fs::write(d.join("t.cpp"), "int n = sizeof(hf);\n").unwrap();
        let flags = ["-std=c++26", "-freflection", "-fkiln-written-refs", "-v"];
        let run = |rest: &[&str]| ok(&d, &[&flags, rest].concat());
        let o = run(&["-fkiln-pch-snapshot", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        assert_eq!(note(&o), "written", "{}", o.stderr);
        let read = |file: &str| {
            run(&["-fsyntax-only", "-fkiln-dump-written-refs", "-include-pch", file, "t.cpp"])
        };
        let row = "h.h:2:24-2:25  expr  'f' -> f@h.h:1:5 op=^^ ";
        let current = read("h.pch");
        assert_eq!(note(&current), USED, "{}", current.stderr);
        assert!(current.stdout.contains(row), "{}", current.stdout);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        for older in [353u32, 362] {
            let edited = with_section(&pch, |b: &[u8]| {
                [&b[..8], &older.to_le_bytes()[..], &b[12..]].concat()
            });
            std::fs::write(d.join("older.pch"), edited).unwrap();
            let o = read("older.pch");
            let why = format!("not used: its section has format version {older}, expected ");
            assert!(note(&o).starts_with(&why), "{}", o.stderr);
            assert!(o.stdout.contains(row), "{}", o.stdout);
        }
    }

    /// The destructor use must survive either split. The pattern can
    /// already exist when the default is parsed, or be parsed on restore.
    #[test]
    fn an_extended_temporary_requests_the_check_across_a_preamble() {
        let header =
            include_str!("../../../tests/conformance/dcl.fct.default/Inputs/unused-check.h");
        let (types, _) = header.split_once("void f(").unwrap();
        let default = "void f(U<B> b = nullptr);";
        let pattern = "U<B> mk(); template<class X> void t() { auto&& r = mk(); }";
        for (prefix, rest) in [(pattern, default), (default, pattern)] {
            let d = scratch("extended-temporary");
            std::fs::write(d.join("h.h"), format!("{types}{prefix}\n")).unwrap();
            std::fs::write(d.join("t.cpp"), format!("{rest}\nvoid h() {{ t<int>(); }}\n")).unwrap();
            for level in ["-fclang-compat=19", "-fclang-compat=22"] {
                let flags = [level, "-std=gnu++23"];
                let build = ok(
                    &d,
                    &[&flags[..], &["-v", "-x", "c++-header", "h.h", "-o", "h.pch"]].concat(),
                );
                assert_eq!(note(&build), "written", "{}", build.stderr);
                for mode in ["-fsyntax-only", "-c"] {
                    let run =
                        |inc: &[&str]| kiln(&d, &[&flags[..], inc, &[mode, "t.cpp"]].concat());
                    let verbose = run(&["-v", "-include-pch", "h.pch"]);
                    assert_eq!(note(&verbose), USED, "{}", verbose.stderr);
                    let restored = run(&["-include-pch", "h.pch"]);
                    let plain = run(&["-include", "h.h"]);
                    assert_eq!(restored.code, 1, "{}", restored.stderr);
                    assert_eq!(plain.code, restored.code);
                    assert_eq!(restored.stderr, plain.stderr);
                    assert!(
                        restored.stderr.contains("invalid application of 'sizeof'"),
                        "{}",
                        restored.stderr
                    );
                    assert!(restored.stderr.contains("U<B>::~U"), "{}", restored.stderr);
                }
            }
        }
    }

    /// A header can end with a check whose only request is a default.
    /// Restore its direct referrer and look up its final use mark.
    #[test]
    fn default_checks_survive_restore() {
        let d = scratch("default-checks");
        let header =
            include_str!("../../../tests/conformance/dcl.fct.default/Inputs/unused-check.h");
        std::fs::write(d.join("h.h"), header).unwrap();
        let flags = ["-std=c++20", "-v", "-Wall", "-Wextra"];
        let build = ok(&d, &[&flags[..], &["-x", "c++-header", "h.h", "-o", "h.pch"]].concat());
        assert_eq!(note(&build), "written", "{}", build.stderr);
        // Completing B supplies a definition in the AST. It appears in
        // the IR only if something uses the referring destructor too.
        for (src, expected, emitted) in [
            ("", 0, 0),
            ("struct B {};", 0, 0),
            ("void use() { f(); }", 1, 0),
            ("void use() { U<B> u; }", 1, 0),
            ("struct B { ~B(); }; void use() { f(); }", 0, 1),
        ] {
            std::fs::write(d.join("t.cpp"), src).unwrap();
            let run = |inc: &[&str]| {
                kiln(&d, &[&flags[..], inc, &["-S", "-emit-llvm", "t.cpp", "-o", "-"]].concat())
            };
            let restored = run(&["-include-pch", "h.pch"]);
            assert_eq!(note(&restored), USED, "{}", restored.stderr);
            assert_eq!(restored.code, expected, "{src}: {}", restored.stderr);
            assert!(!restored.stderr.contains("[-Wundefined-inline]"), "{}", restored.stderr);
            if expected == 1 {
                assert!(
                    restored.stderr.contains("invalid application of 'sizeof'"),
                    "{}",
                    restored.stderr
                );
            } else {
                assert_eq!(restored.stdout, run(&["-include", "h.h"]).stdout);
                let definitions = restored
                    .stdout
                    .lines()
                    .filter(|l| l.starts_with("define ") && l.contains("1DI1BEclE"));
                assert_eq!(definitions.count(), emitted, "{}", restored.stdout);
            }
        }
    }

    /// [temp.point]/7: both calls precede the definition of P. The first
    /// body is needed for constant initialization after restore. The other
    /// has only its original request, drained at the end of the unit.
    /// The header itself must pass a standalone compile, so P is completed
    /// at its end. The snapshot stops before the drain.
    #[test]
    fn held_constexpr_requests_survive_restore() {
        let d = scratch("held-constexpr");
        std::fs::write(
            d.join("h.h"),
            r"struct P;
template<int I, class T> constexpr void check() { static_assert(sizeof(T) > 0); }
void first() { check<10, P>(); }
void second() { check<20, P>(); }
struct P {};
",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "constinit int value = (check<10, P>(), 13);\n").unwrap();
        let flags = ["-std=c++20", "-v"];
        let run = |rest: &[&str]| ok(&d, &[&flags, rest].concat());
        let built = run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
        assert_eq!(note(&built), "written", "{}", built.stderr);
        let ir = |inc: &[&str]| run(&[inc, &["-S", "-emit-llvm", "t.cpp", "-o", "-"]].concat());
        let restored = ir(&["-include-pch", "h.pch"]);
        assert_eq!(note(&restored), USED, "{}", restored.stderr);
        assert_eq!(restored.stdout, ir(&["-include", "h.h"]).stdout);
        let text = restored.stdout;
        assert!(
            text.lines().any(|l| l.starts_with("@value =") && l.contains("global i32 13")),
            "{text}"
        );
        assert!(!text.contains("@llvm.global_ctors"), "{text}");
        for suffix in ["5checkILi10E", "5checkILi20E"] {
            let definitions =
                text.lines().filter(|l| l.starts_with("define ") && l.contains(suffix));
            assert_eq!(definitions.count(), 1, "{text}");
        }
    }

    /// The standalone header completes P and passes both assertions.
    /// Completing Late after restore fails the second assertion at the
    /// drain. Both request notes still point into the prefix.
    #[test]
    fn deferred_check_keeps_its_callers_across_restore() {
        let d = scratch("deferred-callers");
        std::fs::write(
            d.join("h.h"),
            r"struct P;
struct Late;
template<class> struct Dep { using type = Late; };
template<class T> constexpr void check() {
  static_assert(sizeof(T) > 0);
  static_assert(!requires { sizeof(typename Dep<T>::type); });
}
template<class T> constexpr void wrap() { check<T>(); }
void first() { wrap<P>(); }
struct P {};
",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "struct Late {};\n").unwrap();
        let built = ok(&d, &["-std=c++23", "-v", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        assert_eq!(note(&built), "written", "{}", built.stderr);
        let check = |flag, path| {
            let o = kiln(&d, &["-std=c++23", "-v", flag, path, "-fsyntax-only", "t.cpp"]);
            assert_eq!(o.code, 1, "{}", o.stderr);
            assert!(o.stderr.contains("static assertion failed"), "{}", o.stderr);
            o
        };
        let restored = check("-include-pch", "h.pch");
        assert_eq!(note(&restored), USED, "{}", restored.stderr);
        let replay = check("-include", "h.h");
        let chain = |o: &Out| {
            o.stderr
                .lines()
                .filter(|line| line.contains("requested here"))
                .map(|line| line[line.find("h.h:").unwrap()..].to_owned())
                .collect::<Vec<_>>()
        };
        let notes = chain(&restored);
        assert_eq!(notes, chain(&replay));
        assert_eq!(notes.len(), 2, "{}", restored.stderr);
        assert!(notes[0].starts_with("h.h:8:") && notes[0].contains("check<P>"));
        assert!(notes[1].starts_with("h.h:9:") && notes[1].contains("wrap<P>"));
    }

    /// A tag can stay incomplete throughout. The two calls to get share
    /// one definition. The initializer needs initial before the drain.
    #[test]
    fn declared_only_tag_has_one_runtime_body_and_static_initialization() {
        let d = scratch("held-tag");
        let src = include_str!("../../../tests/conformance/temp.inst/Inputs/held-tag.h");
        let (header, rest) = src.split_once("static_assert").unwrap();
        std::fs::write(d.join("h.h"), header).unwrap();
        std::fs::write(d.join("t.cpp"), format!("static_assert{rest}")).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for opt in ["-O0", "-O2"] {
                let flags = ["-std=c++20", "-v", compat, opt];
                let run = |rest: &[&str]| ok(&d, &[&flags, rest].concat());
                let built = run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
                assert_eq!(note(&built), "written", "{}", built.stderr);
                let ir = run(&["-include-pch", "h.pch", "-S", "-emit-llvm", "t.cpp", "-o", "-"]);
                assert_eq!(note(&ir), USED, "{}", ir.stderr);
                let text = ir.stdout;
                assert!(
                    text.lines().any(|l| l.starts_with("@stored =") && l.contains("global i32 23")),
                    "{text}"
                );
                assert!(!text.contains("@llvm.global_ctors"), "{text}");
                let defs =
                    text.lines().filter(|l| l.starts_with("define ") && l.contains("3getEv("));
                assert_eq!(defs.count(), 1, "{text}");
            }
        }
    }

    /// WP-1397 (spec/pch.md "Format versioning"): a PCH from another
    /// snapshot format version, another schema hash, with no snapshot
    /// section (what 1.1.0 wrote), or from another kiln is never misread:
    /// each compile ends as the replay's ([cpp.include]/2: as if the header
    /// were included), with `-Wpch-snapshot-unused` where the configuration
    /// is what differs, or in a clean error that the PCH must be rebuilt.
    #[test]
    fn cross_version() {
        let d = built("xver", &[]);
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let compile = |file: &str, extra: &[&str]| {
            let mut a = vec!["-std=c++20", "-isystem", "sys", "-include-pch", file, "-v"];
            a.extend_from_slice(extra);
            a.extend_from_slice(&["-S", "-emit-llvm", "t.cpp", "-o", "-"]);
            kiln(&d, &a)
        };
        let replay = compile("h.pch", &["-fno-kiln-pch-snapshot"]);
        assert_eq!(replay.code, 0, "{}", replay.stderr);
        assert!(replay.stdout.contains("define"), "{}", replay.stdout);
        let restored = compile("h.pch", &[]);
        assert_eq!(note(&restored), USED, "{}", restored.stderr);
        assert_eq!(restored.stdout, replay.stdout);
        // Another snapshot format version (a newer kiln's; an older one
        // is `section_header`'s version 0) and another schema hash (a
        // build whose snapshotted types differ): the configuration
        // differs, so the consumer warns and replays.
        let cur = format_version();
        let schema: Box<Edit> = Box::new(|b: &[u8]| {
            let mut b = b.to_vec();
            b[12] ^= 0x5a;
            b
        });
        // 362: the last without the candidates of successful calls (WP-5763).
        for (name, edit, why) in [
            other_format(cur + 1),
            // 418: the last without direct referrers (WP-6973).
            other_format(418),
            // 417: the last without held constexpr requests (WP-6967).
            other_format(417),
            other_format(362),
            ("schema.pch".into(), schema, "written by another build (schema hash)".into()),
        ] {
            let name = name.as_str();
            std::fs::write(d.join(name), with_section(&pch, edit)).unwrap();
            let o = compile(name, &[]);
            assert_eq!(o.code, 0, "{name}: {}", o.stderr);
            assert_eq!(note(&o), format!("not used: {why}"), "{name}");
            assert!(
                o.stderr.contains(&format!(
                    "warning: precompiled header '{name}' was built with a different configuration ({why}); \
                     the header is processed again [-Wpch-snapshot-unused]"
                )),
                "{name}: {}",
                o.stderr
            );
            assert_eq!(o.stdout, replay.stdout, "{name}");
        }
        // No snapshot section (1.1.0's record, or `-fno-kiln-pch-snapshot`):
        // a quiet replay, `-v` only.
        let o = ok(
            &d,
            &["-std=c++20", "-isystem", "sys", "-fno-kiln-pch-snapshot", "-x", "c++-header"]
                .into_iter()
                .chain(["h.h", "-o", "none.pch"])
                .collect::<Vec<_>>(),
        );
        assert!(notes(&o).is_empty(), "{}", o.stderr);
        let o = compile("none.pch", &[]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert_eq!(note(&o), "not used: the PCH has no snapshot section");
        assert!(!o.stderr.contains("warning:"), "{}", o.stderr);
        assert_eq!(o.stdout, replay.stdout);
        // Another kiln in the record: the warning, and the header again.
        // With the record check off, the snapshot (which this build wrote:
        // its identity is in the section, not the record) restores.
        let other =
            |l: &str| l.starts_with("kiln ").then(|| "kiln 0.9.0 - -fclang-compat=22".to_owned());
        std::fs::write(d.join("old.pch"), with_record_line(&pch, other)).unwrap();
        let o = compile("old.pch", &[]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        let why = "not used: another build of kiln wrote it: 0.9.0 -; this is ";
        assert!(note(&o).starts_with(why), "{}", o.stderr);
        assert!(o.stderr.contains("[-Wpch-snapshot-unused]"), "{}", o.stderr);
        assert_eq!(o.stdout, replay.stdout);
        let o = compile("old.pch", &["-Xclang", "-fno-validate-pch"]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert_eq!(note(&o), "matches; restoring it", "{}", o.stderr);
        assert_eq!(o.stdout, replay.stdout);
        // Another kiln in the snapshot's identity (the same schema): the
        // `kiln build` component refuses it with the warning, and the
        // header is replayed.
        let version = env!("CARGO_PKG_VERSION").as_bytes();
        let needle = [b"kiln ", version].concat();
        let other_build = move |s: &[u8]| {
            let at = s.windows(needle.len()).position(|w| w == needle.as_slice()).unwrap();
            let mut s = s.to_vec();
            for b in &mut s[at + 5..at + 5 + version.len()] {
                if b.is_ascii_digit() {
                    *b = b'9';
                }
            }
            s
        };
        std::fs::write(d.join("build.pch"), with_section(&pch, other_build)).unwrap();
        let o = compile("build.pch", &[]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(note(&o).starts_with("not used: kiln build differs"), "{}", o.stderr);
        assert!(o.stderr.contains("[-Wpch-snapshot-unused]"), "{}", o.stderr);
        assert_eq!(o.stdout, replay.stdout);
        // An older record format (`KILNPCH 1`, before the section block):
        // the error says the PCH is no longer supported.
        let v1 = |l: &str| (l == "KILNPCH 2").then(|| "KILNPCH 1".to_owned());
        std::fs::write(d.join("v1.pch"), with_record_line(&pch, v1)).unwrap();
        let o = compile("v1.pch", &[]);
        assert_eq!(o.code, 1, "{}", o.stderr);
        assert!(
            o.stderr.contains(
                "error: PCH file 'v1.pch' uses an older format that is no longer supported"
            ),
            "{}",
            o.stderr
        );
    }

    /// `pch` as another build of the same kiln version writes it: in the
    /// record's line, and in the snapshot's identity too with `section`.
    fn of_another_build(pch: &[u8], section: bool) -> (String, Vec<u8>) {
        let mine = kiln_driver::version::build_id().expect("a test build knows its sources");
        let other = "0".repeat(mine.len());
        let line = |l: &str| l.starts_with("kiln ").then(|| l.replace(mine, &other));
        let mut out = with_record_line(pch, line);
        if section {
            let edit = |s: &[u8]| {
                let at = s.windows(mine.len()).position(|w| w == mine.as_bytes()).unwrap();
                [&s[..at], other.as_bytes(), &s[at + mine.len()..]].concat()
            };
            out = with_section(&out, edit);
        }
        let version = env!("CARGO_PKG_VERSION");
        let why =
            format!("another build of kiln wrote it: {version} {other}; this is {version} {mine}");
        (why, out)
    }

    /// WP-5749: what another build of kiln stored in a PCH is never used,
    /// with the compiler at the same path: the consumer warns, naming both
    /// builds, and processes the header again, so its output is that of
    /// the plain `-include`; for `-include-pch` and for a PCH found beside
    /// the header. The group makes it an error, a plain `-Werror` does not.
    #[test]
    fn another_build_at_the_same_path() {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let d = built("another-build", &[level]);
            let pch = std::fs::read(d.join("h.pch")).unwrap();
            let own = ok(&d, &consume(&[level]));
            assert_eq!(note(&own), USED, "{level}: {}", own.stderr);
            // The system header changes behind its recorded time: a
            // restore has the old `V`, a replay the new one.
            let s = d.join("sys/s.h");
            let t0 = mtime(&s);
            std::fs::write(&s, "#define V 2\n").unwrap();
            set_mtime(&s, t0);
            let compile = |pre: &[&str], extra: &[&str]| {
                let mut a = vec!["-std=c++20", level, "-isystem", "sys"];
                a.extend_from_slice(pre);
                a.extend_from_slice(extra);
                a.extend_from_slice(&["-S", "-emit-llvm", "t.cpp", "-o", "-"]);
                kiln(&d, &a)
            };
            let include = compile(&["-include", "h.h"], &[]);
            assert_eq!((include.code, include.stderr.as_str()), (0, ""), "{level}");
            assert!(include.stdout.contains("[2 x i32]"), "{level}: {}", include.stdout);
            for section in [false, true] {
                let (why, other) = of_another_build(&pch, section);
                std::fs::write(d.join("other.pch"), &other).unwrap();
                std::fs::write(d.join("h.h.pch"), &other).unwrap();
                for (pre, name) in
                    [(["-include-pch", "other.pch"], "other.pch"), (["-include", "h.h"], "h.h.pch")]
                {
                    let text = format!(
                        "precompiled header '{name}' was built with a different configuration \
                         ({why}); the header is processed again"
                    );
                    for extra in [&[][..], &["-Werror"]] {
                        let o = compile(&pre, extra);
                        assert_eq!(o.code, 0, "{level} {name}: {}", o.stderr);
                        let want = format!(
                            "warning: {text} [-Wpch-snapshot-unused]\n1 warning generated.\n"
                        );
                        assert_eq!(o.stderr, want, "{level}");
                        assert_eq!(o.stdout, include.stdout, "{level} {name}");
                    }
                    let o = compile(&pre, &["-Wno-pch-snapshot-unused"]);
                    assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{level} {name}");
                    assert_eq!(o.stdout, include.stdout, "{level} {name}");
                    let o = compile(&pre, &["-Werror=pch-snapshot-unused"]);
                    assert_eq!(o.code, 1, "{level} {name}: {}", o.stderr);
                    let want = format!(
                        "error: {text} [-Werror,-Wpch-snapshot-unused]\n1 error generated.\n"
                    );
                    assert_eq!((o.stderr, o.stdout), (want, String::new()), "{level}");
                }
            }
            // The record's check off: the snapshot's own identity decides.
            let no_validate = ["-include-pch", "other.pch", "-Xclang", "-fno-validate-pch"];
            let o = compile(&no_validate, &["-v"]);
            assert_eq!(o.code, 0, "{level}: {}", o.stderr);
            assert!(note(&o).starts_with("not used: kiln build differs"), "{}", o.stderr);
            assert!(o.stderr.contains("[-Wpch-snapshot-unused]"), "{}", o.stderr);
            assert_eq!(o.stdout, include.stdout, "{level}");
        }
    }

    /// WP-5824 over WP-5749: a PCH holds the certificates of the build that
    /// wrote it, and new keys of its reader take them over: three aliases of
    /// the header and three new ones of the unit. The snapshot is built over
    /// a system header where all six are certified; the text is then the one
    /// whose values follow an exception specification no row names. Written
    /// by another build the snapshot is not used, and all six are charged.
    #[test]
    fn certificates_of_another_build_are_not_used() {
        let now = "struct X { X(); };
template <class V> struct Cl { Cl() noexcept(sizeof(V) == 8 && noexcept(X())); };
template <int N> struct I { static constexpr int n = N; };
constexpr int fx() { return noexcept(Cl<long>()) ? 1 : 2; }
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return wv<Cl<long>>; }
template <class T> constexpr T va = fx();
template <class T> constexpr T vb = wv<Cl<long>>;
template <class T> constexpr int vc = va<long>;
template <class T> using RA = I<va<T>>;
template <class T> using RB = I<vb<T>>;
template <class T> using RC = I<vc<T>>;
using ra = RA<int>;
using rb = RB<int>;
using rc = RC<int>;
";
        let unit = "template <class T> using UA = I<va<T>>;
template <class T> using UB = I<vb<T>>;
template <class T> using UC = I<vc<T>>;
using ua = UA<int>;
using ub = UB<int>;
using uc = UC<int>;
";
        // The same length and lines, with nothing to charge.
        let mut then = now.to_owned();
        for read in ["noexcept(Cl<long>()) ? 1 : 2", "noexcept(U()) ? 1 : 2"] {
            assert_eq!(then.matches(read).count(), 1);
            then = then.replace(read, &format!("{:<1$}", 2, read.len()));
        }
        let certs = |o: &Out| -> Vec<String> {
            let mut all: Vec<String> = Vec::new();
            for l in o.stdout.lines().filter_map(|l| l.strip_prefix("keys  key=alias:")) {
                if let (Some((name, _)), Some((_, cert))) =
                    (l.split_once('@'), l.split_once(" cert="))
                {
                    all.push(format!("{name}={cert}"));
                }
            }
            all.sort();
            all
        };
        let all = |c: u8| ["RA", "RB", "RC", "UA", "UB", "UC"].map(|n| format!("{n}={c}"));
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let d = scratch("another-build-certificates");
            let s = d.join("sys/s.h");
            std::fs::write(&s, &then).unwrap();
            std::fs::write(d.join("h.h"), "#include <s.h>\n").unwrap();
            std::fs::write(d.join("t.cpp"), unit).unwrap();
            let flags = ["-std=c++20", level, "-isystem", "sys", "-fkiln-written-ref-keys", "-v"];
            let run = |extra: &[&str]| ok(&d, &[&flags[..], extra].concat());
            run(&["-x", "c++-header", "h.h", "-o", "h.pch"]);
            let read = ["-fkiln-dump-written-refs", "-fsyntax-only", "t.cpp", "-include-pch"];
            let own = run(&[&read[..], &["h.pch"]].concat());
            assert_eq!(note(&own), USED, "{level}: {}", own.stderr);
            assert_eq!(certs(&own), all(1), "{level}");

            let t0 = mtime(&s);
            std::fs::write(&s, now).unwrap();
            set_mtime(&s, t0);
            let pch = std::fs::read(d.join("h.pch")).unwrap();
            for section in [false, true] {
                std::fs::write(d.join("other.pch"), of_another_build(&pch, section).1).unwrap();
                let o = run(&[&read[..], &["other.pch"]].concat());
                assert!(o.stderr.contains("[-Wpch-snapshot-unused]"), "{level}: {}", o.stderr);
                assert_eq!(certs(&o), all(0), "{level}");
            }
        }
    }

    /// WP-5749: the predefined macros' data can be another when a PCH is read
    /// than when it was written: other files in the directory of before, or
    /// another directory (`KILN_RESOURCE_DIR`). The snapshot holds the old
    /// macros and is not used, with `-fno-validate-pch` too; the header is
    /// read again with the reader's, as `-include` reads it.
    #[test]
    fn other_predefined_macros_beside_kiln() {
        let d = scratch("other-predefines");
        let name = "x86_64-unknown-linux-gnu.c++26.txt";
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resource/predefines");
        let text = std::fs::read_to_string(source.join(name)).unwrap();
        let older =
            text.replace("__cpp_deleted_function 202403L", "__cpp_deleted_function 200000L");
        assert_ne!(older, text);
        for (dir, text) in [("old", &older), ("new", &text)] {
            std::fs::create_dir_all(d.join(dir).join("predefines")).unwrap();
            std::fs::write(d.join(dir).join("predefines").join(name), text).unwrap();
        }
        let header = "extern int a[__cpp_deleted_function >= 202403L ? 1 : 2];\n";
        std::fs::write(d.join("h.h"), header).unwrap();
        std::fs::write(d.join("t.cpp"), "int a[__cpp_deleted_function >= 202403L ? 1 : 2];\n")
            .unwrap();
        let run = |dir: &str, args: &[&str]| {
            let o = Command::new(kilnpp())
                .args(["-std=c++26", "--target=x86_64-unknown-linux-gnu"])
                .args(args)
                .env("KILN_RESOURCE_DIR", d.join(dir))
                .current_dir(&*d)
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
            assert!(o.status.success(), "{dir} {args:?}: {stderr}");
            (stderr, String::from_utf8_lossy(&o.stdout).into_owned())
        };
        run("old", &["-fkiln-pch-snapshot", "-x", "c++-header", "h.h", "-o", "h.pch"]);
        let compile = |dir: &str, pre: &[&str]| {
            run(dir, &[pre, &["-S", "-emit-llvm", "t.cpp", "-o", "-"]].concat())
        };
        let (own, out) = compile("old", &["-v", "-include-pch", "h.pch"]);
        assert!(own.contains(&format!("': snapshot {USED}")), "{own}");
        assert!(out.contains("[2 x i32]"), "{out}");
        for same_directory in [false, true] {
            if same_directory {
                std::fs::write(d.join("old/predefines").join(name), &text).unwrap();
            }
            let dir = if same_directory { "old" } else { "new" };
            let (_, include) = compile(dir, &["-include", "h.h"]);
            assert!(include.contains("[1 x i32]"), "{include}");
            for extra in [&[][..], &["-Xclang", "-fno-validate-pch"]] {
                let pre = [&["-v", "-include-pch", "h.pch"], extra].concat();
                let (err, out) = compile(dir, &pre);
                assert_eq!(out, include, "{dir} {extra:?}");
                assert!(err.contains("': snapshot not used: "), "{dir} {extra:?}: {err}");
                if same_directory {
                    assert!(err.contains("predefined macros differ"), "{extra:?}: {err}");
                }
            }
        }
    }

    /// WP-5749: a PCH of another build cannot be replaced by text that is
    /// gone: an error, for the header (the record's file check) and for a
    /// system header it includes, which that check skips.
    #[test]
    fn another_build_without_the_header() {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            for (gone, want) in [
                ("h.h", "h.h' referenced by AST file 'h.pch'"),
                ("sys/s.h", "fatal error: 's.h' file not found"),
            ] {
                let d = built("another-build-gone", &[level]);
                let bytes = std::fs::read(d.join("h.pch")).unwrap();
                std::fs::write(d.join("h.pch"), of_another_build(&bytes, true).1).unwrap();
                std::fs::remove_file(d.join(gone)).unwrap();
                let mut a = vec!["-std=c++20", level, "-isystem", "sys", "-include-pch", "h.pch"];
                a.extend_from_slice(&["-S", "-emit-llvm", "t.cpp", "-o", "-"]);
                let o = kiln(&d, &a);
                assert_eq!(o.code, 1, "{level} {gone}: {}", o.stderr);
                assert!(o.stderr.contains("fatal error: "), "{level} {gone}: {}", o.stderr);
                assert!(o.stderr.contains(want), "{level} {gone}: {}", o.stderr);
                assert!(o.stdout.is_empty(), "{level} {gone}: {}", o.stdout);
            }
        }
    }

    /// WP-5749: a header that changed since stays the record's error, for
    /// another build's PCH as for this one's, named or found beside the
    /// header.
    #[test]
    fn another_build_with_a_changed_header() {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let d = built("another-build-changed", &[level]);
            let pch = std::fs::read(d.join("h.pch")).unwrap();
            std::fs::write(d.join("h.h.pch"), of_another_build(&pch, true).1).unwrap();
            std::fs::write(d.join("h.h"), format!("{HEADER}int more;\n")).unwrap();
            for pre in [["-include-pch", "h.h.pch"], ["-include", "h.h"]] {
                let mut a = vec!["-std=c++20", level, "-isystem", "sys"];
                a.extend_from_slice(&pre);
                a.extend_from_slice(&["-S", "-emit-llvm", "t.cpp", "-o", "-"]);
                let o = kiln(&d, &a);
                assert_eq!(o.code, 1, "{level}: {}", o.stderr);
                let want = "has been modified since the precompiled header 'h.h.pch' was built: size changed";
                assert!(o.stderr.contains(want), "{level}: {}", o.stderr);
                assert!(o.stdout.is_empty(), "{level}: {}", o.stdout);
            }
        }
    }

    /// WP-5749: `-include-pch <dir>` takes the PCH of this build before
    /// one of another build that sorts first.
    #[test]
    fn a_directory_prefers_the_pch_of_this_build() {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let d = built("another-build-dir", &[level]);
            let pch = std::fs::read(d.join("h.pch")).unwrap();
            std::fs::create_dir(d.join("dir")).unwrap();
            std::fs::write(d.join("dir/a.pch"), of_another_build(&pch, true).1).unwrap();
            std::fs::write(d.join("dir/b.pch"), &pch).unwrap();
            let args = ["-std=c++20", level, "-isystem", "sys", "-include-pch", "dir", "-v"];
            let o = ok(&d, &[&args[..], &["-fsyntax-only", "t.cpp"]].concat());
            assert_eq!(note(&o), USED, "{level}: {}", o.stderr);
            assert!(notes(&o)[0].contains("b.pch"), "{level}: {}", o.stderr);
            assert!(!o.stderr.contains("warning:"), "{level}: {}", o.stderr);
        }
    }

    /// WP-5749: a directory that holds only another build's PCH gives what
    /// that file gives when it is named itself: the warning, and the IR of
    /// a plain `-include`; an error with `-Werror=pch-snapshot-unused`.
    #[test]
    fn a_directory_of_another_builds_pch() {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let d = built("another-build-only-dir", &[level]);
            let pch = std::fs::read(d.join("h.pch")).unwrap();
            std::fs::create_dir(d.join("dir")).unwrap();
            std::fs::write(d.join("dir/a.pch"), of_another_build(&pch, true).1).unwrap();
            let run = |header: [&str; 2], more: &[&str]| {
                let args = ["-std=c++20", level, "-isystem", "sys", header[0], header[1]];
                let out = ["-S", "-emit-llvm", "t.cpp", "-o", "-"];
                kiln(&d, &[&args[..], more, &out].concat())
            };
            let o = run(["-include-pch", "dir"], &[]);
            assert_eq!(o.code, 0, "{level}: {}", o.stderr);
            assert!(o.stderr.starts_with("warning: precompiled header "), "{level}: {}", o.stderr);
            for part in ["a.pch' was built", "another build of kiln", "[-Wpch-snapshot-unused]"] {
                assert!(o.stderr.contains(part), "{level} {part}: {}", o.stderr);
            }
            let plain = run(["-include", "h.h"], &[]);
            assert_eq!((plain.code, plain.stderr.as_str()), (0, ""), "{level}");
            assert_eq!(o.stdout, plain.stdout, "{level}");
            let o = run(["-include-pch", "dir"], &["-Werror=pch-snapshot-unused"]);
            assert_eq!(o.code, 1, "{level}: {}", o.stderr);
            assert!(o.stdout.is_empty(), "{level}: {}", o.stdout);
        }
    }

    /// `=check`: clean when the snapshot and replay agree; a system header
    /// changed behind the recorded time makes them differ, an error naming
    /// the first differing line.
    #[test]
    fn check_mode() {
        let d = built("check", &[]);
        let o = ok(&d, &consume(&["-fkiln-pch-snapshot=check", "-fdump-ast"]));
        assert!(!o.stderr.contains("differs from replaying"), "{}", o.stderr);
        assert!(o.stdout.contains("VarDecl"), "the job's own dump: {}", o.stdout);
        let s = d.join("sys/s.h");
        let t0 = mtime(&s);
        std::fs::write(&s, "#define V 2\n").unwrap();
        set_mtime(&s, t0);
        let o = kiln(&d, &consume(&["-fkiln-pch-snapshot=check"]));
        assert_eq!(o.code, 1, "{}", o.stderr);
        assert!(
            o.stderr.contains(
                "error: the snapshot of precompiled header 'h.pch' differs from replaying the header: "
            ),
            "{}",
            o.stderr
        );
        // A compile reports it too, and writes no output.
        let o = kiln(
            &d,
            &[
                "-std=c++20",
                "-isystem",
                "sys",
                "-include-pch",
                "h.pch",
                "-fkiln-pch-snapshot=check",
                "-S",
                "-emit-llvm",
                "t.cpp",
                "-o",
                "t.ll",
            ],
        );
        assert_eq!(o.code, 1, "{}", o.stderr);
        assert!(o.stderr.contains("differs from replaying the header"), "{}", o.stderr);
    }

    /// `=check` with a prefix that warns: the restore does not show the
    /// header's warning again (WP-1394) and the replay does, so `=check`
    /// compares the main file's diagnostics only, and finds no difference;
    /// what the compile prints is the replay's.
    #[test]
    fn check_mode_prefix_warns() {
        let d = scratch("check-warns");
        std::fs::write(d.join("h.h"), "#warning \"the prefix warns\"\nstruct S { int a; };\n")
            .unwrap();
        std::fs::write(d.join("t.cpp"), "#warning \"the main file warns\"\nS s{0};\n").unwrap();
        let o = ok(
            &d,
            &["-std=c++20", "-fkiln-pch-snapshot", "-x", "c++-header", "h.h", "-o", "h.pch"],
        );
        assert!(o.stderr.contains("the prefix warns"), "{}", o.stderr);
        let o = ok(
            &d,
            &[
                "-std=c++20",
                "-include-pch",
                "h.pch",
                "-fkiln-pch-snapshot=check",
                "-fdump-ast",
                "-fsyntax-only",
                "t.cpp",
            ],
        );
        assert!(!o.stderr.contains("differs from replaying"), "{}", o.stderr);
        // The output is the replay's (spec/pch.md), so the
        // prefix's warning is shown once, as without the option.
        assert_eq!(o.stderr.matches("warning: \"the prefix warns\"").count(), 1, "{}", o.stderr);
        assert_eq!(o.stderr.matches("warning: \"the main file warns\"").count(), 1, "{}", o.stderr);
    }

    /// WP-3281 (spec/pch.md "Silent-failure marks"): a specialization the
    /// prefix failed to form silently keeps its mark in the restored AST,
    /// and the consumer's checker finds nothing (the ledger was flushed
    /// before the snapshot).
    #[test]
    fn subst_failed_marks_round_trip() {
        let d = scratch("subst-failed");
        std::fs::write(
            d.join("h.h"),
            "template <class T> auto g(T t) -> decltype(t.size());\n\
             int g(...);\n\
             inline int u() { return g(1); }\n",
        )
        .unwrap();
        std::fs::write(d.join("t.cpp"), "int main() { return u() - g(2.0); }\n").unwrap();
        let o = ok(
            &d,
            &["-std=c++20", "-fkiln-pch-snapshot", "-v", "-x", "c++-header", "h.h", "-o", "h.pch"],
        );
        assert_eq!(note(&o), "written", "{}", o.stderr);
        let o = ok(
            &d,
            &[
                "-std=c++20",
                "-include-pch",
                "h.pch",
                "-v",
                "-fkiln-verify-subst-failed",
                "-fdump-ast=all-files",
                "-fsyntax-only",
                "t.cpp",
            ],
        );
        assert!(note(&o).contains(USED), "{}", o.stderr);
        assert!(!o.stderr.contains("internal check failed"), "{}", o.stderr);
        // `g<int>` from the prefix, `g<double>` from the main file, both
        // under the prefix's template.
        let marked =
            o.stdout.lines().filter(|l| l.contains("subst-failed=function-signature")).count();
        assert_eq!(marked, 2, "{}", o.stdout);
    }

    /// WP-4668: PCH snapshots carry both `ColdExprData::dtor_written_type` and
    /// the companion `RefRole::Type` written-reference entries for explicit
    /// destructor calls (including member alias `Expected<T>::~Expected()`),
    /// matching replay and direct include, and older C++ snapshots without the
    /// `destructor written types` policy component replay.
    #[test]
    #[allow(clippy::too_many_lines, reason = "end-to-end PCH snapshot + replay + old-policy test")]
    fn destructor_written_types_round_trip() {
        const HDR: &str = "\
struct Impl { ~Impl() {} };
template <typename T>
struct Expected {
  using error_type = Impl;
  Impl *get();
  ~Expected() { get()->~error_type(); }
};
namespace detail {
struct Box { ~Box() {} };
using BoxAlias = Box;
}
namespace legacy::detail {
struct Item { ~Item() {} };
}
namespace legacy {
struct Wrapper {
  detail::Item member;
  void destroy() { member.detail::Item::~Item(); }
};
}
namespace fwd_ns {
class Buf;
template <class T> T as();
class Buf { public: ~Buf() {} };
inline void destroy_unqual() { as<Buf>().~Buf(); }
}
namespace scalar_ns { using ScalarAlias = int; }
inline void destroy_alias(detail::Box *bp, int *ip) {
  using namespace detail;
  bp->~BoxAlias();
  ip->scalar_ns::ScalarAlias::~ScalarAlias();
}
";
        const MAIN: &str = "\
void force(Expected<int> *e, detail::Box *b, int *ip) {
  e->~Expected();
  destroy_alias(b, ip);
  fwd_ns::destroy_unqual();
  legacy::Wrapper w;
  w.destroy();
}
";
        let d = scratch("dtor-written-types-pch");
        std::fs::write(d.join("h.h"), HDR).unwrap();
        std::fs::write(d.join("t.cpp"), MAIN).unwrap();

        let pre = ok(
            &d,
            &[
                "-std=c++20",
                "-fkiln-written-refs",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ],
        );
        assert_eq!(note(&pre), "written", "{}", pre.stderr);

        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let old = with_identity_component(&pch, "destructor written types", None);

        let direct = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-dump-written-refs",
                "-include",
                "h.h",
                "t.cpp",
            ],
        );
        let replay = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fno-kiln-pch-snapshot",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.pch",
                "t.cpp",
            ],
        );
        let restored = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-pch-snapshot",
                "-v",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.pch",
                "t.cpp",
            ],
        );
        assert_eq!(note(&restored), USED, "{}", restored.stderr);
        assert_eq!(restored.stdout, direct.stdout, "restored PCH dump differs from direct");
        assert_eq!(restored.stdout, replay.stdout, "restored PCH dump differs from replay");
        assert!(
            restored
                .stdout
                .lines()
                .any(|l| l.contains("type  'error_type' -> Expected::error_type")
                    && l.contains("tilde=")
                    && l.contains("dtor-of=member@")),
            "missing ~error_type companion Type row with dtor-of:\n{}",
            restored.stdout
        );
        assert!(
            restored.stdout.lines().any(|l| l.contains("type  'BoxAlias' -> detail::BoxAlias")
                && l.contains("tilde=")
                && l.contains("dtor-of=member@")
                && l.contains("udir=")),
            "missing ~BoxAlias companion Type row with dtor-of and udir:\n{}",
            restored.stdout
        );
        assert!(
            restored.stdout.lines().any(|l| l.contains("type  'Item' -> legacy::detail::Item")
                && l.contains("tilde=")
                && l.contains("dtor-of=member@")),
            "missing qualified ~Item companion Type row with dtor-of:\n{}",
            restored.stdout
        );
        assert!(
            restored.stdout.lines().any(|l| l.contains("type  'Buf' -> fwd_ns::Buf")
                && l.contains("tilde=")
                && l.contains("dtor-of=member@")),
            "missing unqualified ~Buf companion Type row with dtor-of:\n{}",
            restored.stdout
        );
        assert!(
            restored
                .stdout
                .lines()
                .any(|l| l.contains("type  'ScalarAlias' -> scalar_ns::ScalarAlias")
                    && l.contains("tilde=")
                    && !l.contains("dtor-of=")),
            "scalar pseudo-destructor must not carry dtor-of:\n{}",
            restored.stdout
        );

        // Older C++ snapshot without the `destructor written types` policy component replays.
        std::fs::write(d.join("h.pch"), &old).unwrap();
        let old_run = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-Xclang",
                "-fno-validate-pch",
                "-fkiln-written-refs",
                "-fkiln-pch-snapshot",
                "-v",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.pch",
                "t.cpp",
            ],
        );
        assert_eq!(
            note(&old_run),
            "not used: destructor written types differ",
            "{}",
            old_run.stderr
        );
        assert_eq!(old_run.stdout, direct.stdout);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-4799 (`[basic.scope.pdecl]`, `[class.mem.general]`, `[cpp.include]`;
    /// spec/ast.md §19, spec/pch.md): `DeclExtent::order_exempt` survives a PCH
    /// snapshot round-trip for both collapsed-macro and plain class-body
    /// declarations (`DeclOrder::contains` is false on the exempt region and
    /// `DeclOrder::locus_order` returns `None` within a collapsed macro or the
    /// true source order across separated bounds and into the consumer file).
    #[test]
    #[allow(clippy::too_many_lines, reason = "end-to-end PCH restore + in-process DeclOrder check")]
    fn decl_extent_order_exempt_round_trip() {
        use std::cmp::Ordering;
        use std::sync::Arc;

        use kiln_ast::decl::DeclKind;
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_lex::{Interner, Std};
        use kiln_parse::{ConstexprLimits, ParseOptions};
        use kiln_pp::{PpOptions, Preprocessor};
        use kiln_sema::target::Target;
        use kiln_source::SourceManager;

        const HDR: &str = "\
namespace legacy::detail {}
#define M(decl) \\
  namespace legacy::detail::inner { decl } \\
  struct Collapsed { void run() { using namespace legacy::detail; } };
M(int macro_fn();)
void earlier();
struct Plain { void pm() { using namespace legacy::detail; } };
void later();
";
        const MAIN: &str = "void after_pch();\n";

        let d = scratch("order-exempt-pch");
        std::fs::write(d.join("h.h"), HDR).unwrap();
        std::fs::write(d.join("t.cpp"), MAIN).unwrap();

        let pre = ok(
            &d,
            &[
                "-std=c++20",
                "-fkiln-decl-extents",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ],
        );
        assert_eq!(note(&pre), "written", "{}", pre.stderr);

        let direct = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-decl-extents",
                "-fkiln-dump-decl-extents",
                "-include",
                "h.h",
                "t.cpp",
            ],
        );
        let restored_cli = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-decl-extents",
                "-fkiln-pch-snapshot",
                "-v",
                "-fkiln-dump-decl-extents",
                "-include-pch",
                "h.pch",
                "t.cpp",
            ],
        );
        assert_eq!(note(&restored_cli), USED, "{}", restored_cli.stderr);
        assert_eq!(
            restored_cli.stdout, direct.stdout,
            "restored PCH decl-extents dump differs from direct"
        );

        // Decode the real PCH snapshot section, restore SourceManager /
        // Interner / DiagEngine / Preprocessor / Sema, continue into `t.cpp`,
        // and verify `order_exempt`, `contains`, and `locus_order` directly.
        let pch = std::fs::read(d.join("h.pch")).unwrap();
        let lay = kiln_driver::pch_fuzz::layout(&pch).expect("pch layout");
        let section = &pch[lay.snapshot().expect("snapshot section")];
        let roots_start =
            kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
        let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
        let sm: SourceManager = reader.get().expect("SourceManager");
        let interner: Arc<Interner> = reader.get().expect("Interner");
        let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        engine.snap_restore(&mut reader).expect("DiagEngine");
        let mut pp = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx20));
        pp.snap_restore(&mut reader).expect("Preprocessor");
        let popts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..ParseOptions::default() };
        let target = Target::from_triple(kiln_driver::toolchain::Target::host().triple)
            .expect("host target");
        let mut sema = kiln_parse::new_sema(
            Arc::clone(&interner),
            &engine,
            target.clone(),
            &popts,
            ConstexprLimits::default(),
        );
        sema.snap_restore(&mut reader).expect("Sema");
        let _ = pp.snap_restore_record(&mut reader).expect("PpRecord");
        let main_id =
            sm.add_virtual(&d.join("t.cpp").to_string_lossy(), MAIN.to_owned()).expect("main file");
        pp.enter_next_main_file(main_id).expect("enter main file");
        let (tu, _pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
        assert_eq!(engine.error_count(), 0);

        let ast = &tu.ast;
        assert!(ast.decl_extents.is_on(), "restored AST must have decl_extents on");
        assert_eq!(ast.decl_order_violations(&sm), Vec::<String>::new());

        let find = |kind: DeclKind, name: &str| {
            let hits: Vec<_> = ast
                .decl_extents
                .iter()
                .map(|(id, _)| id)
                .filter(|&id| {
                    let d = ast.decls.get(id);
                    d.kind() == kind
                        && d.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
                })
                .collect();
            assert_eq!(hits.len(), 1, "expected one {kind:?} named {name}, got {hits:?}");
            hits[0]
        };

        let macro_fn = find(DeclKind::Function, "macro_fn");
        let collapsed = find(DeclKind::CXXRecord, "Collapsed");
        let run = find(DeclKind::CXXMethod, "run");
        let earlier = find(DeclKind::Function, "earlier");
        let plain = find(DeclKind::CXXRecord, "Plain");
        let pm = find(DeclKind::CXXMethod, "pm");
        let later = find(DeclKind::Function, "later");
        let after_pch = find(DeclKind::Function, "after_pch");
        let udirs: Vec<_> = ast
            .decl_extents
            .iter()
            .map(|(id, _)| id)
            .filter(|&id| ast.decls.get(id).kind() == DeclKind::UsingDirective)
            .collect();
        assert_eq!(udirs.len(), 2, "expected collapsed + plain using-directives");
        let (macro_udir, plain_udir) = (udirs[0], udirs[1]);

        // Restored `DeclExtent::order_exempt` flag matches every exempt / ordered decl.
        for d in [run, macro_udir, pm, plain_udir] {
            let ext = ast.decl_extents.get(d).expect("extent row");
            assert!(ext.order_exempt, "restored class-body decl {d:?} must keep order_exempt=true");
        }
        for d in [macro_fn, collapsed, earlier, plain, later, after_pch] {
            let ext = ast.decl_extents.get(d).expect("extent row");
            assert!(!ext.order_exempt, "non-exempt decl {d:?} must keep order_exempt=false");
        }

        // `DeclOrder::contains` and `DeclOrder::locus_order` on the restored AST.
        let order = ast.decl_order(&sm);
        for d in [macro_fn, collapsed, earlier, plain, later, after_pch] {
            assert!(order.contains(d), "ordered decl {d:?} must be in DeclOrder");
        }
        for d in [run, macro_udir, pm, plain_udir] {
            assert!(!order.contains(d), "exempt decl {d:?} must not be in DeclOrder");
        }
        assert_eq!(order.locus_order(macro_fn, collapsed), Some(Ordering::Less));
        assert_eq!(order.locus_order(macro_udir, collapsed), None);
        assert_eq!(order.locus_order(macro_udir, macro_fn), None);
        assert_eq!(order.locus_order(macro_udir, run), None);
        assert_eq!(order.locus_order(macro_udir, after_pch), Some(Ordering::Less));
        assert_eq!(order.locus_order(plain_udir, earlier), Some(Ordering::Greater));
        assert_eq!(order.locus_order(earlier, plain_udir), Some(Ordering::Less));
        assert_eq!(order.locus_order(plain_udir, later), Some(Ordering::Less));
        assert_eq!(order.locus_order(later, plain_udir), Some(Ordering::Greater));
        assert_eq!(order.locus_order(plain_udir, after_pch), Some(Ordering::Less));
        assert_eq!(order.locus_order(after_pch, plain_udir), Some(Ordering::Greater));

        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-4856 (`[namespace.udecl]/1`, `[temp.variadic]/5`): a pack-expanded
    /// `using typename Ts::In...;` in a header class template survives a PCH
    /// snapshot round-trip, instantiating for pack sizes 0, 1, and 2 (same
    /// alias / diamond base) with identical written-refs and reporting the
    /// empty-pack diagnostic when a deferred member referencing `In` is
    /// instantiated in the consumer.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "end-to-end PCH snapshot round-trip, written-refs, and empty-pack error test"
    )]
    fn pack_using_typename_round_trip() {
        const HDR: &str = "\
struct Base {
  struct In {
    static constexpr int k = 7;
    template <class U> struct Rebind { static constexpr int m = sizeof(U) + k; };
  };
};
struct Shared {
  static constexpr int k = 42;
  template <class U> struct Rebind { static constexpr int m = sizeof(U) + k; };
};
struct A1 { using In = Shared; int f(int x) { return x + 1; } };
struct A2 { using In = Shared; int f(double x) { return int(x) + 2; } };
template <class... Ts> struct Box : Ts... {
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
template <class... Ts> struct EmptyOk : Ts... {
  using typename Ts::In...;
  int a = 1;
  int use_in() { return In::k; }
};
template <class... Ts> struct Mixed : Ts... {
  using typename Ts::In...;
  using Ts::f...;
  static constexpr int w = In::k;
};
";
        const MAIN: &str = "\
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
        const EMPTY_ERR: &str = "int bad() { EmptyOk<> e; return e.use_in(); }\n";

        let d = scratch("wp4856-pack-using-typename-pch");
        std::fs::write(d.join("h.h"), HDR).unwrap();
        std::fs::write(d.join("t.cpp"), MAIN).unwrap();
        std::fs::write(d.join("err.cpp"), EMPTY_ERR).unwrap();

        let pre = ok(
            &d,
            &[
                "-std=c++20",
                "-fkiln-written-refs",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ],
        );
        assert_eq!(note(&pre), "written", "{}", pre.stderr);

        let direct = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-dump-written-refs",
                "-include",
                "h.h",
                "t.cpp",
            ],
        );
        let restored = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-pch-snapshot",
                "-v",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.pch",
                "t.cpp",
            ],
        );
        assert_eq!(note(&restored), USED, "{}", restored.stderr);
        assert_eq!(restored.stdout, direct.stdout, "restored PCH written-refs differs from direct");

        let err_run = kiln(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-pch-snapshot",
                "-v",
                "-include-pch",
                "h.pch",
                "err.cpp",
            ],
        );
        assert_eq!(err_run.code, 1, "expected empty-pack error:\n{}", err_run.stderr);
        assert_eq!(note(&err_run), USED, "{}", err_run.stderr);
        assert!(
            err_run
                .stderr
                .contains("error: member using declaration 'In' instantiates to an empty pack"),
            "unexpected error:\n{}",
            err_run.stderr
        );

        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-4885 (`[temp.dep.type]/1-2`, `[temp.res.general]`, `[namespace.udecl]/1`,
    /// `[temp.variadic]/5`): out-of-line member definitions whose return type,
    /// parameter type, static data member type, or nested qualifier writes
    /// `typename Box<T>::In` / `typename PBox<Ts...>::In` for an
    /// `UnresolvedUsingTypename` member survive a PCH snapshot round-trip and
    /// preserve written-refs equivalence with direct inclusion.
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "end-to-end PCH snapshot round-trip, written-refs equality, and empty-pack error"
    )]
    fn out_of_line_using_typename_pch_snapshot() {
        const HDR: &str = "\
struct Base {
  struct In {
    static constexpr int k = 7;
    struct Sub { int d = 13; };
    template <class U> struct Rebind { using type = U; int m = 42; };
    int v = 7;
  };
};
struct Shared {
  struct Sub { int d = 13; };
  int v = 42;
};
struct A1 { using In = Shared; };
struct A2 { using In = Shared; };
template <class T> struct Box : T {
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
template <class... Ts> struct PBox : Ts... {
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
template <class... Ts> struct EmptyBox : Ts... {
  using typename Ts::In...;
  In g(In);
};
template <class... Ts>
typename EmptyBox<Ts...>::In EmptyBox<Ts...>::g(In a) { return a; }
";
        const MAIN: &str = "\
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
        const EMPTY_ERR: &str = "EmptyBox<> bad;\n";

        let d = scratch("wp4885-out-of-line-using-typename-pch");
        std::fs::write(d.join("h.h"), HDR).unwrap();
        std::fs::write(d.join("t.cpp"), MAIN).unwrap();
        std::fs::write(d.join("err.cpp"), EMPTY_ERR).unwrap();

        let pre = ok(
            &d,
            &[
                "-std=c++20",
                "-fkiln-written-refs",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ],
        );
        assert_eq!(note(&pre), "written", "{}", pre.stderr);

        let direct = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-dump-written-refs",
                "-include",
                "h.h",
                "t.cpp",
            ],
        );
        let restored = ok(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-written-refs",
                "-fkiln-pch-snapshot",
                "-v",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "h.pch",
                "t.cpp",
            ],
        );
        assert_eq!(note(&restored), USED, "{}", restored.stderr);
        assert_eq!(restored.stdout, direct.stdout, "restored PCH written-refs differs from direct");

        let err_run = kiln(
            &d,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-fkiln-pch-snapshot",
                "-v",
                "-include-pch",
                "h.pch",
                "err.cpp",
            ],
        );
        assert_eq!(err_run.code, 1, "expected empty-pack error:\n{}", err_run.stderr);
        assert_eq!(note(&err_run), USED, "{}", err_run.stderr);
        assert!(
            err_run
                .stderr
                .contains("error: member using declaration 'In' instantiates to an empty pack"),
            "unexpected error:\n{}",
            err_run.stderr
        );

        let _ = std::fs::remove_dir_all(&d);
    }
}

/// WP-1394: the consumer's behaviour on a restore.
#[allow(clippy::many_single_char_names, reason = "d(ir), r(eplay), s(napshot), o(utput)")]
mod behaviour {

    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use crate::scratch::scratch;

    fn kiln_bin(cxx: bool) -> PathBuf {
        let k = PathBuf::from(env!("CARGO_BIN_EXE_kiln"));
        if cxx { k.with_file_name("kiln++") } else { k }
    }

    fn have(tool: &str) -> bool {
        Command::new(tool)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    }

    fn write(d: &Path, files: &[(&str, &str)]) {
        for (f, t) in files {
            std::fs::write(d.join(f), t).unwrap();
        }
    }

    struct Out {
        code: i32,
        stderr: String,
    }

    fn run_with(prog: &Path, dir: &Path, args: &[&str]) -> Out {
        let o = Command::new(prog)
            .args(args)
            .current_dir(dir)
            .env("KILN_SNAP_TIMING", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(!stderr.contains("panicked"), "{} {args:?} panicked:\n{stderr}", prog.display());
        Out { code: o.status.code().unwrap_or(-1), stderr }
    }

    fn kiln(dir: &Path, args: &[&str]) -> Out {
        run_with(&kiln_bin(true), dir, args)
    }

    /// The stderr without the `-v` banner, the snapshot's timing lines and
    /// `-v` notes.
    fn diags(o: &Out) -> String {
        let e = o.stderr.as_str();
        let e = e.split_once("End of search list.\n").map_or(e, |(_, r)| r);
        e.lines()
            .filter(|l| {
                !l.starts_with("snapshot-timing: ") && !l.starts_with("note: precompiled header")
            })
            .fold(String::new(), |mut out, l| {
                out.push_str(l);
                out.push('\n');
                out
            })
    }

    fn restored(o: &Out) -> bool {
        o.stderr.lines().any(|l| l.starts_with("snapshot-timing: restore "))
    }

    /// Builds `pch` from `header` with `flags`; asserts the snapshot was
    /// written.
    fn produce(d: &Path, flags: &[&str], lang: &str, header: &str, pch: &str) -> Out {
        let mut a: Vec<&str> = flags.to_vec();
        a.extend(["-fkiln-pch-snapshot=write", "-v", "-x", lang, header, "-o", pch]);
        let o = kiln(d, &a);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(o.stderr.contains(&format!("'{pch}': snapshot written")), "{}", o.stderr);
        o
    }

    /// The consumer's compile of `main` with `pch`, by replay
    /// (`-fno-kiln-pch-snapshot`) and by snapshot (the default, WP-1404):
    /// (replay, snapshot). `extra` comes after `-include-pch`.
    fn both(d: &Path, flags: &[&str], pch: &str, extra: &[&str]) -> (Out, Out) {
        let mut a: Vec<&str> = flags.to_vec();
        a.extend(["-include-pch", pch]);
        a.extend(extra);
        let mut r = a.clone();
        r.push("-fno-kiln-pch-snapshot");
        let replay = kiln(d, &r);
        a.push("-v");
        let snap = kiln(d, &a);
        (replay, snap)
    }

    const DIAG_PREFIX: &str = "#warning \"the prefix warns\"\n\
    [[deprecated]] inline int old_api() { return 1; }\n\
    inline int uses_old() { return old_api(); }\n\
    template <class T> int needs_member(T t) { return t.member; }\n";
    const DIAG_MAIN: &str = "int f() { return old_api(); }\n\
    int g() { return needs_member(1); }\n";

    /// The header's own warnings are shown when the PCH is built, not when it
    /// is used, and the summary counts the consumer's only: clang's PCH.
    /// clang 19:
    /// `clang++-19 -std=c++26 -x c++-header p.h -o p.pch` prints the two
    /// prefix warnings ("2 warnings generated."); `clang++-19 -std=c++26
    /// -include-pch p.pch -fsyntax-only m.cpp` prints `m.cpp:1:18: warning:
    /// 'old_api' is deprecated`, `p.h:4:52: error: member reference base type
    /// 'int' is not a structure or union` and "1 warning and 1 error
    /// generated.".
    #[test]
    fn header_diagnostics_are_not_shown_again() {
        let d = scratch("diag");
        write(&d, &[("p.h", DIAG_PREFIX), ("m.cpp", DIAG_MAIN)]);
        let p = produce(&d, &["-std=c++26"], "c++-header", "p.h", "p.pch");
        assert!(p.stderr.contains("2 warnings generated."), "{}", p.stderr);
        let (replay, snap) = both(&d, &["-std=c++26"], "p.pch", &["-fsyntax-only", "m.cpp"]);
        assert!(restored(&snap), "{}", snap.stderr);
        assert_eq!((replay.code, snap.code), (1, 1));
        assert!(replay.stderr.contains("3 warnings and 1 error generated."), "{}", replay.stderr);
        let s = diags(&snap);
        assert!(s.ends_with("1 warning and 1 error generated.\n"), "{s}");
        assert!(!s.contains("the prefix warns") && !s.contains("p.h:3:"), "{s}");
        assert!(s.contains("m.cpp:1:18: warning: 'old_api' is deprecated"), "{s}");
        assert!(s.contains("p.h:4:52: error: member reference base type 'int'"), "{s}");
        assert!(snap.stderr.contains("the header reported 2 diagnostic(s)"), "{}", snap.stderr);
        assert!(
            snap.stderr.contains("'p.pch': snapshot restored; the 2 warning(s) and error(s)"),
            "{}",
            snap.stderr
        );
        if have("clang++-19") {
            let c = Path::new("clang++-19");
            let o = run_with(c, &d, &["-std=c++26", "-x", "c++-header", "p.h", "-o", "c.pch"]);
            assert!(o.stderr.contains("2 warnings generated."), "{}", o.stderr);
            let o =
                run_with(c, &d, &["-std=c++26", "-include-pch", "c.pch", "-fsyntax-only", "m.cpp"]);
            assert!(o.stderr.ends_with("1 warning and 1 error generated.\n"), "{}", o.stderr);
        }
    }

    /// A prefix with warnings gets a snapshot; with `-Werror` they are errors
    /// and there is no PCH at all.
    #[test]
    fn werror_prefix_has_no_snapshot() {
        let d = scratch("werror");
        write(&d, &[("p.h", "#warning \"w\"\nint x;\n")]);
        produce(&d, &["-std=c++26"], "c++-header", "p.h", "p.pch");
        let o = kiln(
            &d,
            &[
                "-std=c++26",
                "-Werror",
                "-fkiln-pch-snapshot=write",
                "-v",
                "-x",
                "c++-header",
                "p.h",
            ],
        );
        assert_eq!(o.code, 1, "{}", o.stderr);
        assert!(o.stderr.contains("error: \"w\" [-Werror,-W#warnings]"), "{}", o.stderr);
        assert!(!o.stderr.contains("snapshot written"), "{}", o.stderr);
        assert!(!d.join("p.h.pch").exists());
    }

    /// State that affects later diagnostics is carried: a `#pragma clang
    /// diagnostic push` left open with its mappings, a `GCC diagnostic`
    /// mapping, and the warnings kiln gives once (an undefined internal
    /// function used in the prefix is reported once, at its first use).
    /// Same as replay; clang 19's PCH prints the same three warnings.
    #[test]
    fn diagnostic_state_is_carried() {
        let d = scratch("pragmas");
        write(
            &d,
            &[
                (
                    "p.h",
                    "static int internal_undefined();\n\
                     inline int pfx() { return internal_undefined(); }\n\
                     #pragma GCC diagnostic warning \"-Wshadow\"\n\
                     #pragma clang diagnostic push\n\
                     #pragma clang diagnostic ignored \"-Wunused-variable\"\n",
                ),
                (
                    "m.cpp",
                    "int quiet() { int a = 1; return internal_undefined(); }\n\
                     #pragma clang diagnostic pop\n\
                     int loud(int x) { int b = 1; { int x = 2; (void)x; } return 0; }\n",
                ),
            ],
        );
        produce(&d, &["-std=c++26", "-Wall"], "c++-header", "p.h", "p.pch");
        let (replay, snap) =
            both(&d, &["-std=c++26", "-Wall"], "p.pch", &["-fsyntax-only", "m.cpp"]);
        assert!(restored(&snap), "{}", snap.stderr);
        assert_eq!(diags(&snap), diags(&replay));
        let s = diags(&snap);
        assert!(!s.contains("unused variable 'a'"), "{s}");
        assert!(s.contains("unused variable 'b'"), "{s}");
        assert!(s.contains("declaration shadows a local variable"), "{s}");
        assert_eq!(s.matches("internal linkage but is not defined").count(), 1, "{s}");
        assert!(s.contains("p.h:1:12: warning: function 'internal_undefined'"), "{s}");
    }

    /// `-verify` with a snapshot (spec/pch.md "Consumer"): restored
    /// when the header reported nothing and holds no directive; a failed
    /// expectation is reported as by replay. Otherwise a silent replay with a
    /// `-v` note. clang 19 restores and does not see the header's
    /// diagnostics or directives (`-Xclang -verify -include-pch p.pch` with a
    /// main file expecting `expected-warning@p.h:1` fails: "expected but not
    /// seen").
    #[test]
    fn verify_consumers() {
        let d = scratch("verify");
        write(
            &d,
            &[
                ("clean.h", "template <class T> int get(T t) { return t.member; }\nint quiet();\n"),
                ("warns.h", "#warning \"pw\"\nint quiet();\n"),
                ("dir.h", "// expected-no-diagnostics\nint quiet();\n"),
                (
                    "ok.cpp",
                    "int f() { return quiet() + nope; } // expected-error {{undeclared identifier}}\n\
                     int g() { return get(1); } // expected-note {{requested here}}\n\
                     // expected-error@clean.h:1 {{member reference base type}}\n",
                ),
                ("bad.cpp", "int f() { return quiet(); } // expected-error {{nothing}}\n"),
                ("mw.cpp", "int h() { return quiet(); } // expected-warning@warns.h:1 {{pw}}\n"),
                ("md.cpp", "int h() { return quiet(); }\n"),
            ],
        );
        for h in ["clean", "warns", "dir"] {
            produce(&d, &["-std=c++26"], "c++-header", &format!("{h}.h"), &format!("{h}.pch"));
        }
        let verify = |pch: &str, main: &str| {
            both(&d, &["-std=c++26"], pch, &["-Xclang", "-verify", "-fsyntax-only", main])
        };
        let (r, s) = verify("clean.pch", "ok.cpp");
        assert!(restored(&s), "{}", s.stderr);
        assert_eq!((r.code, s.code), (0, 0), "{}", s.stderr);
        let (r, s) = verify("clean.pch", "bad.cpp");
        assert!(restored(&s), "{}", s.stderr);
        assert_eq!((r.code, s.code), (1, 1));
        assert_eq!(diags(&s), diags(&r));
        let (r, s) = verify("warns.pch", "mw.cpp");
        assert_eq!((r.code, s.code), (0, 0), "{}", s.stderr);
        assert!(
            s.stderr.contains("snapshot not used (-verify: the header reported 1 diagnostic(s)"),
            "{}",
            s.stderr
        );
        let (r, s) = verify("dir.pch", "md.cpp");
        assert_eq!((r.code, s.code), (0, 0), "{}", s.stderr);
        assert!(s.stderr.contains("'dir.h' may hold -verify directives"), "{}", s.stderr);
    }

    /// [cpp.include] A C header gets a snapshot (tentative definitions,
    /// K&R definitions, `#pragma pack`): the restored compile's IR and
    /// diagnostics are replay's.
    #[test]
    fn c_header() {
        let d = scratch("c");
        write(
            &d,
            &[
                (
                    "p.h",
                    "int counter;\nint counter;\nstatic int add(a, b) int a; int b; { return a + b; }\n\
                     _Static_assert(sizeof(int) == 4, \"int\");\n\
                     static inline int twice(int x) { return add(x, x); }\n\
                     #pragma pack(push, 1)\nstruct packed { char c; int i; };\n#pragma pack(pop)\n",
                ),
                (
                    "m.c",
                    "int vla(int n) { typedef int row[n]; return (int)sizeof(row); }\n\
                     int main(void) { counter++; return twice(counter) + (int)sizeof(struct packed) + vla(2); }\n",
                ),
            ],
        );
        let c = kiln_bin(false);
        let o = run_with(
            &c,
            &d,
            &[
                "-std=c17",
                "-fkiln-pch-snapshot=write",
                "-v",
                "-x",
                "c-header",
                "p.h",
                "-o",
                "p.pch",
            ],
        );
        assert!(o.stderr.contains("snapshot written"), "{}", o.stderr);
        let r = run_with(
            &c,
            &d,
            &[
                "-std=c17",
                "-include-pch",
                "p.pch",
                "-fno-kiln-pch-snapshot",
                "-S",
                "-emit-llvm",
                "m.c",
                "-o",
                "r.ll",
            ],
        );
        // The default consumer restores (WP-1404).
        let s = run_with(
            &c,
            &d,
            &["-std=c17", "-include-pch", "p.pch", "-S", "-emit-llvm", "m.c", "-o", "s.ll"],
        );
        assert!(restored(&s), "{}", s.stderr);
        assert_eq!((r.code, s.code), (0, 0), "{}", s.stderr);
        // The header's K&R warning is the producer's, not shown again.
        assert!(r.stderr.contains("p.h:3:12: warning: a function definition without a prototype"));
        assert_eq!(diags(&s), "");
        let ir = |f: &str| std::fs::read_to_string(d.join(f)).unwrap();
        assert_eq!(ir("s.ll"), ir("r.ll"));
        assert!(ir("s.ll").contains("@counter = dso_local global i32 0"), "{}", ir("s.ll"));
    }

    /// Prefixes that end with open state: carried exactly (a `push_macro`
    /// whose pop is in the main file, `#pragma pack(push)`) or refused at
    /// the producer with a `-v` note (a global module fragment's `module;`);
    /// a header ending inside `#if` is an error, so there is no PCH.
    #[test]
    fn open_state_at_the_end_of_the_prefix() {
        let d = scratch("open");
        write(
            &d,
            &[
                (
                    "p.h",
                    "#define LEVEL 1\n#pragma push_macro(\"LEVEL\")\n#undef LEVEL\n#define LEVEL 2\n\
                     #pragma pack(push, 1)\n",
                ),
                (
                    "m.cpp",
                    "struct S { char c; int i; };\nint packed_fn() { return LEVEL; }\n\
                     #pragma pack(pop)\n#pragma pop_macro(\"LEVEL\")\n\
                     int shown() { return LEVEL * 10 + (int)sizeof(S) + packed_fn(); }\n",
                ),
                ("gmf.h", "module;\n"),
                ("if.h", "#if 1\nint x;\n"),
            ],
        );
        produce(&d, &["-std=c++26"], "c++-header", "p.h", "p.pch");
        let (r, s) = both(&d, &["-std=c++26"], "p.pch", &["-fsyntax-only", "m.cpp"]);
        assert!(restored(&s), "{}", s.stderr);
        assert_eq!((r.code, s.code), (0, 0), "{}", s.stderr);
        assert_eq!(diags(&s), diags(&r));
        let out = |extra: &[&str], f: &str| {
            let mut a =
                vec!["-std=c++26", "-include-pch", "p.pch", "-S", "-emit-llvm", "m.cpp", "-o", f];
            a.extend(extra);
            let o = kiln(&d, &a);
            assert_eq!(o.code, 0, "{}", o.stderr);
            assert_eq!(restored(&o), extra.is_empty(), "{}", o.stderr);
            std::fs::read_to_string(d.join(f)).unwrap()
        };
        let (rl, sl) = (out(&["-fno-kiln-pch-snapshot"], "r.ll"), out(&[], "s.ll"));
        assert_eq!(sl, rl);
        assert!(sl.contains("define dso_local noundef i32 @_Z9packed_fnv()"), "{sl}");
        assert!(sl.contains("ret i32 2"), "{sl}");
        assert!(sl.contains("define dso_local noundef i32 @_Z5shownv()"), "{sl}");
        let o = kiln(
            &d,
            &["-std=c++26", "-fkiln-pch-snapshot=write", "-v", "-x", "c++-header", "gmf.h"],
        );
        assert!(
            o.stderr.contains("snapshot not written: Parser.mods: not at rest"),
            "{}",
            o.stderr
        );
        let o = kiln(&d, &["-std=c++26", "-fkiln-pch-snapshot=write", "-x", "c++-header", "if.h"]);
        assert_eq!(o.code, 1);
        assert!(o.stderr.contains("unterminated conditional directive"), "{}", o.stderr);
        assert!(!d.join("if.h.pch").exists());
    }

    /// WP-4099: `#pragma GCC visibility push(...)` does not carry across a
    /// PCH boundary in either snapshot or replay mode (matching clang 19/22).
    /// Declarations inside the PCH keep their pushed visibility, consumer
    /// declarations do not inherit it, and `#pragma GCC visibility pop` in
    /// the consumer produces `#pragma visibility pop with no matching
    /// #pragma visibility push`.
    #[test]
    fn pragma_visibility_not_carried_across_pch() {
        let d = scratch("vis_boundary");
        write(
            &d,
            &[
                (
                    "p.h",
                    "#pragma once\n\
                     #pragma GCC visibility push(hidden)\n\
                     struct H { void f() {} };\n\
                     template <class T> struct HT { void g() {} };\n",
                ),
                (
                    "nopop.cpp",
                    "void vis_fn() {}\n\
                     int main() { H h; h.f(); HT<int> t; t.g(); vis_fn(); }\n",
                ),
                (
                    "pop.cpp",
                    "void vis_fn() {}\n\
                     #pragma GCC visibility pop\n\
                     int main() { vis_fn(); }\n",
                ),
                (
                    "leading_pop.cpp",
                    "#pragma GCC visibility pop\n\
                     void vis_fn() {}\n",
                ),
                ("extra.h", "void extra_fn() {}\n"),
                ("with_extra.cpp", "int main() { extra_fn(); }\n"),
            ],
        );
        produce(&d, &["-std=c++20"], "c++-header", "p.h", "p.pch");

        // 1. Consumer without pop: PCH entities stay hidden, consumer entities are default.
        let emit_ir = |extra: &[&str], src: &str, f: &str| {
            let mut a =
                vec!["-std=c++20", "-include-pch", "p.pch", "-S", "-emit-llvm", src, "-o", f];
            a.extend(extra);
            let o = kiln(&d, &a);
            assert_eq!(o.code, 0, "{}", o.stderr);
            assert_eq!(restored(&o), !extra.contains(&"-fno-kiln-pch-snapshot"), "{}", o.stderr);
            std::fs::read_to_string(d.join(f)).unwrap()
        };
        let rl = emit_ir(&["-fno-kiln-pch-snapshot"], "nopop.cpp", "r.ll");
        let sl = emit_ir(&[], "nopop.cpp", "s.ll");
        assert_eq!(sl, rl);
        assert!(sl.contains("define dso_local void @_Z6vis_fnv()"), "{sl}");
        assert!(sl.contains("define linkonce_odr hidden void @_ZN1H1fEv("), "{sl}");
        assert!(sl.contains("define linkonce_odr hidden void @_ZN2HTIiE1gEv("), "{sl}");

        // 2. Consumer extra `-include` after `-include-pch`: also does not inherit PCH push.
        let erl =
            emit_ir(&["-fno-kiln-pch-snapshot", "-include", "extra.h"], "with_extra.cpp", "er.ll");
        let esl = emit_ir(&["-include", "extra.h"], "with_extra.cpp", "es.ll");
        assert_eq!(esl, erl);
        assert!(esl.contains("define dso_local void @_Z8extra_fnv()"), "{esl}");

        // 3. Consumer `#pragma GCC visibility pop` (after a decl and at column 1):
        //    both snapshot and replay emit clang's unmatched pop error.
        for (src, line) in [("pop.cpp", 2), ("leading_pop.cpp", 1)] {
            let (r, s) = both(&d, &["-std=c++20"], "p.pch", &["-fsyntax-only", src]);
            assert!(restored(&s), "{}", s.stderr);
            assert_eq!((r.code, s.code), (1, 1), "r={}\ns={}", r.stderr, s.stderr);
            assert_eq!(diags(&s), diags(&r));
            let want = format!(
                "{src}:{line}:13: error: #pragma visibility pop with no matching #pragma visibility push"
            );
            assert!(diags(&s).contains(&want), "got:\n{}", diags(&s));
        }
    }

    /// WP-4099 (r2): a `#pragma GCC visibility push(...)` from a consumer's
    /// own `-include` after `-include-pch` must survive into the consumer's
    /// main file in both snapshot mode (the default) and replay mode
    /// (`-fno-kiln-pch-snapshot`), matching clang 19 (`define hidden @_Z2cfv`).
    #[test]
    fn pragma_visibility_consumer_include_survives_pch() {
        let d = scratch("vis_extra_inc");
        write(
            &d,
            &[
                ("h0.h", "struct Plain { int x; };\n"),
                (
                    "p.h",
                    "#pragma GCC visibility push(hidden)\n\
                     inline int p0() { return 1; }\n",
                ),
                ("extra_push.h", "#pragma GCC visibility push(hidden)\n"),
                ("extra_pop.h", "#pragma GCC visibility pop\n"),
                ("cextra.cpp", "void cf() {}\n"),
                ("cwithp.cpp", "int cg() { return p0(); }\n"),
            ],
        );
        produce(&d, &["-std=c++20"], "c++-header", "h0.h", "h0.pch");
        produce(&d, &["-std=c++20"], "c++-header", "p.h", "p.pch");

        let emit_ir = |pch: &str, extra: &[&str], src: &str, f: &str| {
            let mut a = vec!["-std=c++20", "-include-pch", pch, "-S", "-emit-llvm", src, "-o", f];
            a.extend(extra);
            let o = kiln(&d, &a);
            assert_eq!(o.code, 0, "{}", o.stderr);
            assert_eq!(restored(&o), !extra.contains(&"-fno-kiln-pch-snapshot"), "{}", o.stderr);
            std::fs::read_to_string(d.join(f)).unwrap()
        };

        // Plain PCH + consumer `-include extra_push.h`: `cf()` must be hidden in both modes.
        let r0 = emit_ir(
            "h0.pch",
            &["-fno-kiln-pch-snapshot", "-include", "extra_push.h"],
            "cextra.cpp",
            "r0.ll",
        );
        let s0 = emit_ir("h0.pch", &["-include", "extra_push.h"], "cextra.cpp", "s0.ll");
        assert_eq!(s0, r0);
        assert!(s0.contains("define hidden void @_Z2cfv()"), "{s0}");

        // `-fkiln-pch-snapshot=check` agrees between snapshot and replay.
        let chk = kiln(
            &d,
            &[
                "-std=c++20",
                "-include-pch",
                "h0.pch",
                "-include",
                "extra_push.h",
                "-fkiln-pch-snapshot=check",
                "-fsyntax-only",
                "cextra.cpp",
            ],
        );
        assert_eq!(chk.code, 0, "{}", chk.stderr);

        // PCH with open push + consumer `-include extra_push.h`: `p0()` and `cg()` both hidden.
        let r1 = emit_ir(
            "p.pch",
            &["-fno-kiln-pch-snapshot", "-include", "extra_push.h"],
            "cwithp.cpp",
            "r1.ll",
        );
        let s1 = emit_ir("p.pch", &["-include", "extra_push.h"], "cwithp.cpp", "s1.ll");
        assert_eq!(s1, r1);
        assert!(s1.contains("define hidden noundef i32 @_Z2cgv()"), "{s1}");
        assert!(s1.contains("define linkonce_odr hidden noundef i32 @_Z2p0v()"), "{s1}");

        // PCH with open push + consumer `-include extra_pop.h`: unmatched pop error in both modes.
        let (rp, sp) = both(
            &d,
            &["-std=c++20"],
            "p.pch",
            &["-include", "extra_pop.h", "-fsyntax-only", "cextra.cpp"],
        );
        assert!(restored(&sp), "{}", sp.stderr);
        assert_eq!((rp.code, sp.code), (1, 1), "r={}\ns={}", rp.stderr, sp.stderr);
        let want = "extra_pop.h:1:13: error: #pragma visibility pop with no matching #pragma visibility push";
        assert!(diags(&sp).contains(want), "snap:\n{}", diags(&sp));
        assert!(diags(&rp).contains(want), "replay:\n{}", diags(&rp));
    }

    /// WP-4099 (r2): 2-level and 3-level chained PCHs (with optional consumer
    /// `-include`) drop `#pragma GCC visibility` at *every* PCH boundary in
    /// both snapshot and replay modes, matching clang 19.
    #[test]
    fn pragma_visibility_chained_pch() {
        let d = scratch("vis_chain");
        write(
            &d,
            &[
                (
                    "a.h",
                    "#pragma GCC visibility push(hidden)\n\
                     inline int a0() { return 1; }\n",
                ),
                (
                    "b.h",
                    "inline int b0() { return 2; }\n\
                     #pragma GCC visibility push(hidden)\n\
                     inline int b1() { return 3; }\n",
                ),
                (
                    "c.h",
                    "inline int c0() { return 4; }\n\
                     #pragma GCC visibility push(hidden)\n\
                     inline int c1() { return 5; }\n",
                ),
                ("c2.cpp", "int u2() { return a0() + b0() + b1(); }\n"),
                ("d3.cpp", "int u3() { return a0() + b0() + b1() + c0() + c1(); }\n"),
                ("extra_push.h", "#pragma GCC visibility push(hidden)\n"),
            ],
        );

        produce(&d, &["-std=c++20"], "c++-header", "a.h", "a.pch");
        produce(&d, &["-std=c++20", "-include-pch", "a.pch"], "c++-header", "b.h", "b.pch");
        produce(&d, &["-std=c++20", "-include-pch", "b.pch"], "c++-header", "c.h", "c.pch");

        let emit_ir = |pch: &str, extra: &[&str], src: &str, f: &str| {
            let mut a = vec!["-std=c++20", "-include-pch", pch, "-S", "-emit-llvm", src, "-o", f];
            a.extend(extra);
            let o = kiln(&d, &a);
            assert_eq!(o.code, 0, "{}", o.stderr);
            assert_eq!(restored(&o), !extra.contains(&"-fno-kiln-pch-snapshot"), "{}", o.stderr);
            std::fs::read_to_string(d.join(f)).unwrap()
        };

        // 1. 2-level chain: a0 hidden, b0 default, b1 hidden, u2 default.
        let r2 = emit_ir("b.pch", &["-fno-kiln-pch-snapshot"], "c2.cpp", "r2.ll");
        let s2 = emit_ir("b.pch", &[], "c2.cpp", "s2.ll");
        assert_eq!(s2, r2);
        assert!(s2.contains("define linkonce_odr hidden noundef i32 @_Z2a0v()"), "{s2}");
        assert!(s2.contains("define linkonce_odr dso_local noundef i32 @_Z2b0v()"), "{s2}");
        assert!(s2.contains("define linkonce_odr hidden noundef i32 @_Z2b1v()"), "{s2}");
        assert!(s2.contains("define dso_local noundef i32 @_Z2u2v()"), "{s2}");

        // 2. 2-level chain + consumer `-include extra_push.h`: u2 becomes hidden, b0 stays default.
        let r2e = emit_ir(
            "b.pch",
            &["-fno-kiln-pch-snapshot", "-include", "extra_push.h"],
            "c2.cpp",
            "r2e.ll",
        );
        let s2e = emit_ir("b.pch", &["-include", "extra_push.h"], "c2.cpp", "s2e.ll");
        assert_eq!(s2e, r2e);
        assert!(s2e.contains("define linkonce_odr dso_local noundef i32 @_Z2b0v()"), "{s2e}");
        assert!(s2e.contains("define hidden noundef i32 @_Z2u2v()"), "{s2e}");

        // 3. 3-level chain: a0 hidden, b0 default, b1 hidden, c0 default, c1 hidden, u3 default.
        let r3 = emit_ir("c.pch", &["-fno-kiln-pch-snapshot"], "d3.cpp", "r3.ll");
        let s3 = emit_ir("c.pch", &[], "d3.cpp", "s3.ll");
        assert_eq!(s3, r3);
        assert!(s3.contains("define linkonce_odr hidden noundef i32 @_Z2a0v()"), "{s3}");
        assert!(s3.contains("define linkonce_odr dso_local noundef i32 @_Z2b0v()"), "{s3}");
        assert!(s3.contains("define linkonce_odr hidden noundef i32 @_Z2b1v()"), "{s3}");
        assert!(s3.contains("define linkonce_odr dso_local noundef i32 @_Z2c0v()"), "{s3}");
        assert!(s3.contains("define linkonce_odr hidden noundef i32 @_Z2c1v()"), "{s3}");
        assert!(s3.contains("define dso_local noundef i32 @_Z2u3v()"), "{s3}");

        // 3-level chain under `-fkiln-pch-snapshot=check` also matches.
        let chk = kiln(
            &d,
            &[
                "-std=c++20",
                "-include-pch",
                "c.pch",
                "-fkiln-pch-snapshot=check",
                "-fsyntax-only",
                "d3.cpp",
            ],
        );
        assert_eq!(chk.code, 0, "{}", chk.stderr);
    }

    /// WP-4099 (r2): chained PCH intermediate `-include` visibility pushes
    /// survive into the intermediate PCH (and drop at its boundary), while
    /// unmatched `#pragma GCC visibility pop` inside an intermediate header or
    /// final consumer diagnoses the same error in both snapshot and replay
    /// modes.
    #[test]
    fn pragma_visibility_chained_pch_includes_and_pops() {
        let d = scratch("vis_chain_pop");
        write(
            &d,
            &[
                (
                    "a.h",
                    "#pragma GCC visibility push(hidden)\n\
                     inline int a0() { return 1; }\n",
                ),
                (
                    "b.h",
                    "inline int b0() { return 2; }\n\
                     #pragma GCC visibility push(hidden)\n\
                     inline int b1() { return 3; }\n",
                ),
                ("extra_push.h", "#pragma GCC visibility push(hidden)\n"),
                ("b_with_inc.h", "inline int bi0() { return 10; }\n"),
                ("c_with_inc.cpp", "int ui0() { return a0() + bi0(); }\n"),
                ("b_pop.h", "#pragma GCC visibility pop\ninline int bp() { return 0; }\n"),
                ("c_pop.cpp", "#pragma GCC visibility pop\nint up() { return b0(); }\n"),
            ],
        );
        produce(&d, &["-std=c++20"], "c++-header", "a.h", "a.pch");
        produce(&d, &["-std=c++20", "-include-pch", "a.pch"], "c++-header", "b.h", "b.pch");
        produce(
            &d,
            &["-std=c++20", "-include-pch", "a.pch", "-include", "extra_push.h"],
            "c++-header",
            "b_with_inc.h",
            "b_with_inc.pch",
        );

        let emit_ir = |pch: &str, extra: &[&str], src: &str, f: &str| {
            let mut a = vec!["-std=c++20", "-include-pch", pch, "-S", "-emit-llvm", src, "-o", f];
            a.extend(extra);
            let o = kiln(&d, &a);
            assert_eq!(o.code, 0, "{}", o.stderr);
            assert_eq!(restored(&o), !extra.contains(&"-fno-kiln-pch-snapshot"), "{}", o.stderr);
            std::fs::read_to_string(d.join(f)).unwrap()
        };

        // 1. Intermediate producer `-include extra_push.h` survives into `b_with_inc.h`
        //    (`bi0` hidden), then drops at `b_with_inc.pch` boundary (`ui0` default).
        let ri = emit_ir("b_with_inc.pch", &["-fno-kiln-pch-snapshot"], "c_with_inc.cpp", "ri.ll");
        let si = emit_ir("b_with_inc.pch", &[], "c_with_inc.cpp", "si.ll");
        assert_eq!(si, ri);
        assert!(si.contains("define linkonce_odr hidden noundef i32 @_Z2a0v()"), "{si}");
        assert!(si.contains("define linkonce_odr hidden noundef i32 @_Z3bi0v()"), "{si}");
        assert!(si.contains("define dso_local noundef i32 @_Z3ui0v()"), "{si}");

        // 2. Unmatched `pop` in `b_pop.h` when building chained PCH on top of `a.pch`:
        //    fails in both snapshot and replay modes with clang's error.
        let bp_snap = kiln(
            &d,
            &[
                "-std=c++20",
                "-include-pch",
                "a.pch",
                "-x",
                "c++-header",
                "b_pop.h",
                "-o",
                "bp_s.pch",
            ],
        );
        let bp_replay = kiln(
            &d,
            &[
                "-std=c++20",
                "-include-pch",
                "a.pch",
                "-fno-kiln-pch-snapshot",
                "-x",
                "c++-header",
                "b_pop.h",
                "-o",
                "bp_r.pch",
            ],
        );
        assert_eq!((bp_replay.code, bp_snap.code), (1, 1));
        assert_eq!(diags(&bp_snap), diags(&bp_replay));
        assert!(
            diags(&bp_snap).contains(
                "b_pop.h:1:13: error: #pragma visibility pop with no matching #pragma visibility push"
            ),
            "got:\n{}",
            diags(&bp_snap)
        );

        // 3. Unmatched `pop` in consumer `c_pop.cpp` after chained `b.pch`:
        let (rcp, scp) = both(&d, &["-std=c++20"], "b.pch", &["-fsyntax-only", "c_pop.cpp"]);
        assert!(restored(&scp), "{}", scp.stderr);
        assert_eq!((rcp.code, scp.code), (1, 1), "r={}\ns={}", rcp.stderr, scp.stderr);
        assert_eq!(diags(&scp), diags(&rcp));
        assert!(
            diags(&scp).contains(
                "c_pop.cpp:1:13: error: #pragma visibility pop with no matching #pragma visibility push"
            ),
            "got:\n{}",
            diags(&scp)
        );
    }

    /// WP-4111: open `#pragma clang optimize off`, templates defined inside
    /// `optimize off`, and `#pragma comment(lib, ...)` in a PCH prefix carry
    /// across the PCH boundary in both snapshot PCH and replay PCH
    /// (`-fno-kiln-pch-snapshot`), matching clang 19 and 22.
    #[test]
    fn pragma_optimize_and_comment_carried_across_pch() {
        let d = scratch("opt_pch");
        write(
            &d,
            &[
                (
                    "p.h",
                    "#pragma comment(lib, \"from_pch\")\n\
                     #pragma clang optimize off\n\
                     template<typename T> T pch_tmpl_off(T x) { return x + 1; }\n\
                     #pragma clang optimize on\n\
                     inline int pch_fn_on(int x) { return x + 2; }\n\
                     #pragma clang optimize off\n\
                     inline int pch_fn_off(int x) { return x + 3; }\n",
                ),
                (
                    "m.cpp",
                    "#pragma comment(lib, \"from_tu\")\n\
                     int after_pch_still_off(int x) { return x + 10; }\n\
                     #pragma clang optimize on\n\
                     int after_pch_turned_on(int x) {\n\
                         return pch_tmpl_off(x) + pch_fn_on(x) + pch_fn_off(x) + after_pch_still_off(x);\n\
                     }\n",
                ),
            ],
        );
        produce(&d, &["-std=c++20", "-O2"], "c++-header", "p.h", "p.pch");
        let out = |extra: &[&str], f: &str| {
            let mut a = vec![
                "-std=c++20",
                "-O2",
                "-Xclang",
                "-disable-llvm-passes",
                "-include-pch",
                "p.pch",
                "-S",
                "-emit-llvm",
                "m.cpp",
                "-o",
                f,
            ];
            a.extend(extra);
            let o = kiln(&d, &a);
            assert_eq!(o.code, 0, "{}", o.stderr);
            assert_eq!(restored(&o), extra.is_empty(), "{}", o.stderr);
            std::fs::read_to_string(d.join(f)).unwrap()
        };
        let (rl, sl) = (out(&["-fno-kiln-pch-snapshot"], "r.ll"), out(&[], "s.ll"));
        assert_eq!(sl, rl);
        // Verify dependent-libraries metadata from both PCH and main TU.
        assert!(sl.contains("!llvm.dependent-libraries = !{"), "{sl}");
        assert!(sl.contains("!{!\"from_pch\"}"), "{sl}");
        assert!(sl.contains("!{!\"from_tu\"}"), "{sl}");
        // Verify optnone attribute assignment per function.
        let attr_map: std::collections::HashMap<String, String> = sl
            .lines()
            .filter(|l| l.starts_with("attributes #"))
            .map(|l| (l.split_whitespace().nth(1).unwrap().to_owned(), l.to_owned()))
            .collect();
        let has_optnone = |sym: &str| -> bool {
            let def = sl
                .lines()
                .find(|l| l.starts_with("define ") && l.contains(sym))
                .unwrap_or_else(|| panic!("missing definition for {sym} in:\n{sl}"));
            let grp = def.split_whitespace().rfind(|w| w.starts_with('#')).unwrap();
            let attrs = &attr_map[grp];
            attrs.contains("optnone") && attrs.contains("noinline")
        };
        assert!(has_optnone("@_Z19after_pch_still_offi"), "{sl}");
        assert!(!has_optnone("@_Z19after_pch_turned_oni"), "{sl}");
        assert!(has_optnone("@_Z12pch_tmpl_offIiET_S0_"), "{sl}");
        assert!(!has_optnone("@_Z9pch_fn_oni"), "{sl}");
        assert!(has_optnone("@_Z10pch_fn_offi"), "{sl}");
    }

    /// WP-4111: an open `#pragma clang optimize off` in an imported C++20
    /// module interface does NOT leak into the importer (across BMI image,
    /// kind 1, and kind 2), while exported templates defined inside
    /// `optimize off` in the module instantiate with `optnone` / `noinline`.
    #[test]
    fn pragma_optimize_isolated_across_module_import() {
        let d = scratch("opt_mod");
        write(
            &d,
            &[
                (
                    "m.cppm",
                    "export module m;\n\
                     #pragma clang optimize off\n\
                     export int mf() { return 1; }\n\
                     export template<typename T> T mt(T x) { return x + 1; }\n",
                ),
                (
                    "u.cpp",
                    "import m;\n\
                     int uf(int x) { return mf() + mt(x); }\n",
                ),
            ],
        );
        for (label, extra) in [
            ("image", &[][..]),
            ("kind1", &["-fkiln-bmi-kind=1"][..]),
            ("kind2", &["-fkiln-bmi-kind=2"][..]),
        ] {
            let pcm = format!("m_{label}.pcm");
            let mut pre = vec!["-std=c++20", "-O2", "--precompile", "m.cppm", "-o", &pcm];
            pre.extend_from_slice(extra);
            let p = kiln(&d, &pre);
            assert_eq!(p.code, 0, "{label}: {}", p.stderr);
            let mf = format!("-fmodule-file=m={pcm}");
            let ll = format!("u_{label}.ll");
            let u = kiln(
                &d,
                &[
                    "-std=c++20",
                    "-O2",
                    "-Xclang",
                    "-disable-llvm-passes",
                    &mf,
                    "-S",
                    "-emit-llvm",
                    "u.cpp",
                    "-o",
                    &ll,
                ],
            );
            assert_eq!(u.code, 0, "{label}: {}", u.stderr);
            let ir = std::fs::read_to_string(d.join(&ll)).unwrap();
            let attr_map: std::collections::HashMap<String, String> = ir
                .lines()
                .filter(|l| l.starts_with("attributes #"))
                .map(|l| (l.split_whitespace().nth(1).unwrap().to_owned(), l.to_owned()))
                .collect();
            let has_optnone = |sym: &str| -> bool {
                let def = ir
                    .lines()
                    .find(|l| l.starts_with("define ") && l.contains(sym))
                    .unwrap_or_else(|| panic!("{label}: missing {sym} in:\n{ir}"));
                let grp = def.split_whitespace().rfind(|w| w.starts_with('#')).unwrap();
                let attrs = &attr_map[grp];
                attrs.contains("optnone") && attrs.contains("noinline")
            };
            assert!(!has_optnone("@_Z2ufi"), "{label}:\n{ir}");
            assert!(has_optnone("@_ZW1m2mtIiET_S1_"), "{label}:\n{ir}");
        }
    }

    /// The `-MD` list (spec/driver.md "Dependency output"): with
    /// `-include-pch`, the PCH's input files and then the main file, by
    /// replay and by snapshot alike, as clang lists them; with `-include`,
    /// the main file first. clang 19: `clang++-19 -include-pch p.pch -c
    /// m.cpp -MD -MF m.d` writes `m.o: <abs>/p.h <abs>/inner.h m.cpp m.h`;
    /// `-include p.h` writes `m.o: m.cpp p.h inner.h m.h`.
    #[test]
    fn depfile_order() {
        let d = scratch("md");
        write(
            &d,
            &[
                ("p.h", "#include \"inner.h\"\nint pf();\n"),
                ("inner.h", "int inner();\n"),
                ("m.h", "int mh();\n"),
                ("m.cpp", "#include \"m.h\"\nint main() { return pf(); }\n"),
            ],
        );
        produce(&d, &["-std=c++26"], "c++-header", "p.h", "p.pch");
        let dep = |extra: &[&str], f: &str| {
            let mut a = vec!["-std=c++26", "-fsyntax-only", "m.cpp", "-MD", "-MF", f, "-MT", "m.o"];
            a.extend(extra);
            let o = kiln(&d, &a);
            assert_eq!(o.code, 0, "{}", o.stderr);
            std::fs::read_to_string(d.join(f))
                .unwrap()
                .replace("\\\n", "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let replay = dep(&["-include-pch", "p.pch"], "r.d");
        let snap = dep(&["-include-pch", "p.pch", "-fkiln-pch-snapshot=load"], "s.d");
        let plain = dep(&["-include", "p.h"], "p.d");
        assert_eq!(snap, replay);
        assert_eq!(replay, "m.o: p.h inner.h m.cpp m.h");
        assert_eq!(plain, "m.o: m.cpp p.h inner.h m.h");
    }

    /// Chained and module consumers: a PCH built with another `-include-pch`
    /// restores; so does a consumer with `-fmodule-file=` when the producer
    /// had it too. A module unit consumer replays: a replay puts the header
    /// before its module declaration, which is an error ([module.unit]), and
    /// a restore would accept it as clang's PCH does.
    #[test]
    fn chained_and_module_consumers() {
        let d = scratch("chain");
        write(
            &d,
            &[
                ("a.h", "inline int a1() { return 1; }\n"),
                ("b.h", "inline int b1() { return a1() + 1; }\n"),
                ("m.cpp", "int main() { return a1() + b1() - 3; }\n"),
                ("mod.cppm", "export module mod;\nexport inline int mf() { return 2; }\n"),
                ("u.cpp", "import mod;\nint main() { return a1() + mf() - 3; }\n"),
                ("x.cppm", "export module x;\nexport inline int xf() { return a1(); }\n"),
            ],
        );
        produce(&d, &["-std=c++26"], "c++-header", "a.h", "a.pch");
        produce(&d, &["-std=c++26", "-include-pch", "a.pch"], "c++-header", "b.h", "b.pch");
        let ll = |args: &[&str], f: &str| {
            let mut a = args.to_vec();
            a.extend(["-S", "-emit-llvm", "-o", f]);
            let o = kiln(&d, &a);
            (o, std::fs::read_to_string(d.join(f)).unwrap_or_default())
        };
        let (_, r) = ll(&["-std=c++26", "-include-pch", "b.pch", "m.cpp"], "r.ll");
        let (s, sl) = ll(
            &["-std=c++26", "-include-pch", "b.pch", "-fkiln-pch-snapshot=load", "m.cpp"],
            "s.ll",
        );
        assert!(restored(&s), "{}", s.stderr);
        assert_eq!(sl, r);
        let o = kiln(&d, &["-std=c++26", "--precompile", "mod.cppm", "-o", "mod.pcm"]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        produce(&d, &["-std=c++26", "-fmodule-file=mod=mod.pcm"], "c++-header", "a.h", "am.pch");
        let base = ["-std=c++26", "-fmodule-file=mod=mod.pcm", "-include-pch", "am.pch"];
        let (_, r) = ll(&[&base[..], &["u.cpp"]].concat(), "ru.ll");
        let (s, sl) = ll(&[&base[..], &["-fkiln-pch-snapshot=load", "u.cpp"]].concat(), "su.ll");
        assert!(restored(&s), "{}", s.stderr);
        assert_eq!(sl, r);
        let o = kiln(
            &d,
            &[
                "-std=c++26",
                "-include-pch",
                "a.pch",
                "-fkiln-pch-snapshot=load",
                "-v",
                "-fsyntax-only",
                "x.cppm",
            ],
        );
        assert!(!restored(&o), "{}", o.stderr);
        assert!(o.stderr.contains("'x.cppm' is a module unit"), "{}", o.stderr);
        assert!(o.stderr.contains("module declaration must occur at the start"), "{}", o.stderr);
    }

    /// A prefix file whose text changed after the PCH was built, in a way
    /// neither check sees: a system header (the record's check skips system
    /// files, as clang does) edited to the same size with its mtime put back
    /// (the default `-fkiln-pch-validate=mtime` trusts it). The restored
    /// source manager finds the mismatch when it first needs the text (the
    /// note's caret line in `s.h`), and the compile ends with clang's fatal
    /// error instead of rendering blank text ([cpp.include]; spec/pch.md
    /// "Consumer"). WP-1396.
    #[test]
    fn prefix_file_changed_after_the_check() {
        let d = scratch("stale");
        std::fs::create_dir_all(d.join("sys")).unwrap();
        let before = "inline int f(int a, int b) { return a + b; }\nstruct S { int a; };\n";
        let after_ = "inline int f(int x, int y) { return x - y; }\nstruct S { int b; };\n";
        assert_eq!(before.len(), after_.len());
        write(
            &d,
            &[
                ("sys/s.h", before),
                ("p.h", "#include <s.h>\n"),
                ("m.cpp", "int g() { return f(1); }\n"),
            ],
        );
        let flags = ["-std=c++26", "-isystem", "sys"];
        produce(&d, &flags, "c++-header", "p.h", "p.pch");
        let path = d.join("sys/s.h");
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, after_).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(mtime).unwrap();
        let mut a: Vec<&str> = flags.to_vec();
        a.extend([
            "-include-pch",
            "p.pch",
            "-fkiln-pch-snapshot=load",
            "-v",
            "-c",
            "m.cpp",
            "-o",
            "m.o",
        ]);
        let o = kiln(&d, &a);
        assert!(restored(&o), "{}", o.stderr);
        assert_eq!(o.code, 1, "{}", o.stderr);
        assert!(
            o.stderr.contains(
                "s.h' has been modified since the precompiled header 'p.pch' was built: content changed"
            ),
            "{}",
            o.stderr
        );
        assert!(
            o.stderr.contains("m.cpp:1:18: error: no matching function for call to 'f'"),
            "{}",
            o.stderr
        );
        assert!(!d.join("m.o").exists());
    }

    /// WP-1395: a module whose global module fragment includes the prefix's
    /// header again ([module.global.frag]/1). A replay of the prefix records
    /// its declarations for the cross-unit deduplication (spec/modules.md §6),
    /// so the fragment's copy is skipped; a restored snapshot carries the
    /// same keys (`ModSema::prefix_keys`). Before, the restored consumer
    /// reported `template parameter redefines default argument` in the
    /// fragment's copy of the header. clang 19 accepts the program too.
    #[test]
    fn module_fragment_repeats_the_prefix() {
        let d = scratch("gmf");
        write(
            &d,
            &[
                ("h.h", "#pragma once\ntemplate <class R = int> int g() { return 1; }\n"),
                ("p.h", "#include \"h.h\"\n"),
                (
                    "m.cppm",
                    "module;\n#include \"h.h\"\nexport module m;\nexport int f() { return g<int>(); }\n",
                ),
                ("t.cpp", "\nimport m;\nint main() { return f() + g() - 2; }\n"),
            ],
        );
        let o = kiln(&d, &["-std=c++26", "--precompile", "m.cppm", "-o", "m.pcm"]);
        assert_eq!(o.code, 0, "{}", o.stderr);
        let flags = ["-std=c++26", "-fmodule-file=m=m.pcm"];
        produce(&d, &flags, "c++-header", "p.h", "p.pch");
        let (r, s) = both(&d, &flags, "p.pch", &["-fsyntax-only", "t.cpp"]);
        assert_eq!(r.code, 0, "{}", r.stderr);
        assert!(restored(&s), "{}", s.stderr);
        assert_eq!(s.code, 0, "{}", s.stderr);
        assert_eq!(diags(&s), diags(&r));
    }

    const WP4899_PCH_H: &str = "\
template<class T, class U = decltype([]{})> int h(T) { return 1; }
namespace B {
  template<class T, class U, class V = decltype([]{})>
  constexpr auto h(T, U) { return 2; }
  inline constexpr int (*hp_hdr)(int, long) = &h<int, long>;
}
struct C {
  template<class T, class U = decltype([]{})> static int h(T) { return 3; }
};
";

    /// WP-4899: lambda discriminators for function templates with default
    /// template argument lambdas survive PCH snapshot restoration identically
    /// to textual replay and match clang 19/22's textual inclusion (unlike
    /// `clang -include-pch`, which restarts lambda numbering in the consumer
    /// and collides symbols).
    #[test]
    fn pch_snapshot_default_template_arg_lambda_mangling() {
        let d = scratch("wp4899-default-arg-lambda-pch");
        write(
            &d,
            &[
                ("h.h", WP4899_PCH_H),
                (
                    "m.cpp",
                    "int (*p_global)(int) = &h<int>;\n\
                     constexpr int (*p_ns)(int, long) = &B::h<int, long>;\n\
                     int (*p_mem)(int) = &C::h<int>;\n\
                     int use() { return p_global(1) + B::hp_hdr(1, 2L) + p_ns(1, 2L) + p_mem(1); }\n",
                ),
            ],
        );
        produce(&d, &["-std=c++20"], "c++-header", "h.h", "h.pch");
        let replay = kiln(
            &d,
            &[
                "-std=c++20",
                "-include-pch",
                "h.pch",
                "-fno-kiln-pch-snapshot",
                "-S",
                "-emit-llvm",
                "-o",
                "replay.ll",
                "m.cpp",
            ],
        );
        let snap = kiln(
            &d,
            &[
                "-std=c++20",
                "-include-pch",
                "h.pch",
                "-v",
                "-S",
                "-emit-llvm",
                "-o",
                "snap.ll",
                "m.cpp",
            ],
        );
        assert!(restored(&snap), "{}", snap.stderr);
        assert_eq!((replay.code, snap.code), (0, 0), "{}", snap.stderr);
        let replay_ir = std::fs::read_to_string(d.join("replay.ll")).unwrap();
        let snap_ir = std::fs::read_to_string(d.join("snap.ll")).unwrap();
        assert_eq!(snap_ir, replay_ir);
        for sym in [
            "_Z1hIiUlvE0_EiT_",
            "_ZN1B1hIilNS_UlvE0_EEEDaT_T0_",
            "_ZN1B1hIilNS_UlvE2_EEEDaT_T0_",
            "_ZN1C1hIiNS_UlvE0_EEEiT_",
        ] {
            assert!(snap_ir.contains(sym), "missing {sym} in IR:\n{snap_ir}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// WP-1415: a PCH is byte-reproducible (spec/pch.md "Reproducibility").
mod reproducible {

    use std::fmt::Write as _;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, SystemTime};

    use kiln_pp::bmi;

    use crate::scratch::scratch;

    fn kilnpp() -> PathBuf {
        Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
    }

    /// A C++ prefix with class and function templates, generic and
    /// non-generic lambdas, inline and `constexpr` functions, a virtual
    /// class, an enumeration, macros, include guards and a `#pragma once`.
    const CXX: &[(&str, &str)] = &[
        (
            "h.h",
            "#pragma once\n#include <s.h>\n#include \"g.h\"\n#include \"many.h\"\n\
             template <class T> struct Box { T v; constexpr T get() const { return v; } };\n\
             template <class T> constexpr T twice(T x) { return [](T y) { return y + y; }(x); }\n\
             inline int counter() { static int n = 0; return ++n; }\n\
             namespace ns { struct A { virtual ~A() {} int f(int); };\n\
             inline int A::f(int x) { return x * V; } }\n\
             constexpr int k = twice(Box<int>{21}.get());\n\
             inline auto pick = [](auto a, auto b) { return a < b ? b : a; };\n\
             template <class... Ts> constexpr int count(Ts...) { return sizeof...(Ts); }\n\
             static_assert(count(1, 2.0, 'c') == 3 && k == 42);\n\
             enum class E { a, b, c };\n#define MAC(x) ((x) + G)\n",
        ),
        ("g.h", "#ifndef G_H\n#define G_H\n#define G 2\nstruct G1 { int g = G; };\n#endif\n"),
        ("sys/s.h", "#define V 1\ntypedef unsigned long size_type;\n"),
    ];

    /// A C prefix: structures, `static inline` functions, an enumeration,
    /// typedefs, macros and an include guard.
    const C: &[(&str, &str)] = &[
        (
            "h.h",
            "#include <s.h>\n#include \"g.h\"\n#include \"many.h\"\n\
             struct point { int x, y; };\n\
             static inline int add(int a, int b) { return a + b + G; }\n\
             enum color { RED, GREEN, BLUE };\ntypedef struct point point_t;\n\
             #define SQ(x) ((x) * (x))\nextern int table[16];\n",
        ),
        ("g.h", "#ifndef G_H\n#define G_H\n#define G 2\n#endif\n"),
        ("sys/s.h", "#define V 1\ntypedef unsigned long size_type;\n"),
    ];

    /// Writes `files` under `d`, each with the same modification time,
    /// and `many.h`, which includes sixteen guarded headers: enough
    /// entries in the preprocessor's tables of files and guards that a
    /// hash table written in a per-process order would differ.
    fn write(d: &Path, files: &[(&str, &str)]) {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let mut many: Vec<(String, String)> = (0..16)
            .map(|i| {
                let text = format!(
                    "#ifndef M{i}_H\n#define M{i}_H\nstatic inline int m{i}(void) {{ return {i}; }}\n#endif\n"
                );
                (format!("m/m{i}.h"), text)
            })
            .collect();
        let mut all = String::new();
        for i in 0..16 {
            let _ = writeln!(all, "#include \"m/m{i}.h\"");
        }
        many.push(("many.h".to_owned(), all));
        let many = many.iter().map(|(n, t)| (n.as_str(), t.as_str()));
        for (name, text) in files.iter().copied().chain(many) {
            let p = d.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
            f.set_modified(t).unwrap();
        }
    }

    /// Builds `h.h` in `d` into `out` (a fresh process) and returns the bytes.
    fn build(d: &Path, c: bool, out: &str) -> Vec<u8> {
        let (std, lang) = if c { ("-std=c17", "c-header") } else { ("-std=c++20", "c++-header") };
        let o = Command::new(kilnpp())
            .args([std, "-isystem", "sys", "-x", lang, "h.h", "-o", out])
            .current_dir(d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{out}:\n{stderr}");
        assert!(stderr.is_empty(), "{out}:\n{stderr}");
        std::fs::read(d.join(out)).unwrap()
    }

    /// The record's text and the snapshot section of `pch`.
    fn split(pch: &[u8]) -> (String, Vec<u8>) {
        let at = pch.windows(5).position(|w| w == b"\nend ").unwrap();
        let text_end = at + 1 + pch[at + 1..].iter().position(|&b| b == b'\n').unwrap() + 1;
        let text = std::str::from_utf8(&pch[..text_end]).unwrap().to_owned();
        let sections = bmi::read_sections(&pch[text_end..]).unwrap();
        let snap = sections.into_iter().find(|s| s.tag == bmi::SECTION_SNAPSHOT);
        (text, snap.expect("the PCH has a snapshot section").bytes)
    }

    /// The same prefix, built twice with the same command line in the same
    /// directory, gives the same bytes: a C++ prefix and a C one.
    #[test]
    fn same_bytes_twice() {
        for (c, files) in [(false, CXX), (true, C)] {
            let d = scratch(if c { "c" } else { "cxx" });
            write(&d, files);
            let a = build(&d, c, "a.pch");
            let b = build(&d, c, "b.pch");
            let _ = split(&a);
            assert!(a == b, "c={c}: two builds of the same PCH differ");
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    /// Built in another directory with the same relative command line, the
    /// PCH differs only where spec/pch.md "Reproducibility" says: the
    /// record's `cwd` and `file` lines (and its checksums), and the
    /// identity's working directory. With two directories of names of the
    /// same length, putting one's name for the other's makes the record's
    /// lines and the whole snapshot section equal.
    #[test]
    fn another_directory_changes_only_its_paths() {
        let root = scratch("dirs");
        let (d1, d2) = (root.join("one"), root.join("two"));
        for d in [&d1, &d2] {
            std::fs::create_dir_all(d).unwrap();
            write(d, CXX);
        }
        let a = build(&d1, false, "h.pch");
        let b = build(&d2, false, "h.pch");
        assert!(a != b, "the record names the working directory");
        let (n1, n2) = (
            std::fs::canonicalize(&d1).unwrap().display().to_string(),
            std::fs::canonicalize(&d2).unwrap().display().to_string(),
        );
        let ((ta, sa), (tb, sb)) = (split(&a), split(&b));
        let mut differing = Vec::new();
        for (la, lb) in ta.lines().zip(tb.lines()) {
            if la == lb {
                continue;
            }
            let word = la.split(' ').next().unwrap_or("");
            differing.push(word.to_owned());
            if word == "cwd" || word == "file" {
                assert_eq!(la.replace(&n1, &n2), lb, "only the directory differs");
            }
        }
        differing.dedup();
        assert_eq!(differing, ["cwd", "file", "image", "end"], "{ta}\n{tb}");
        assert_eq!(ta.lines().count(), tb.lines().count());
        assert_eq!(sa.len(), sb.len());
        let from_one = sa.windows(n1.len()).filter(|w| *w == n1.as_bytes()).count();
        assert_eq!(from_one, 1, "the directory is in the identity once");
        let mut fixed = sa.clone();
        let at = sa.windows(n1.len()).position(|w| w == n1.as_bytes()).unwrap();
        fixed[at..at + n1.len()].copy_from_slice(n2.as_bytes());
        assert!(fixed == sb, "the snapshot depends on the directory beyond the identity");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Header fixture for [`anon_window_tags_round_trip`].
    const ANON_WINDOW_HEADER: &str = r"
template <class T> int take(T) {
    static int sl = 1;
    return sl++;
}
template <class T> int late_take(T);
template <class T> int vt = sizeof(T) + 7;
template <class T> int after_use(T) { return 3; }

template <class T>
int rec() {
    typedef struct {
        int g() {
            struct N {};
            return take(N{}) + late_take(N{}) + vt<N>;
        }
    } L;
    L l;
    return l.g() + after_use(l);
}

// Instantiate inside the header so `anon_window_tags` and `anon_window` graph
// are non-empty at the PCH snapshot boundary.
inline int from_header() { return rec<int>(); }
template int rec<int>();
";

    fn extract_ir_syms(path: &Path) -> Vec<String> {
        let ir = std::fs::read_to_string(path).unwrap();
        let mut syms = Vec::new();
        for line in ir.lines() {
            if let Some(rest) = line.strip_prefix("define ")
                && let Some(at) = rest.find('@')
            {
                let name = &rest[at + 1..];
                let end = name.find('(').unwrap_or(name.len());
                syms.push(name[..end].to_owned());
            } else if line.starts_with("@_Z")
                && let Some(end) = line.find(" = ")
            {
                syms.push(line[1..end].to_owned());
            }
        }
        syms.sort();
        syms.dedup();
        syms
    }

    /// WP-4263 Stage 2 (PCH round-trip with non-empty `anon_window_tags` and
    /// carried `InstState::anon_window` graph): a header instantiates
    /// `rec<int>()` (populating `anon_window_tags` and `req_edges` before the
    /// snapshot) and references a template `late_take` whose definition lives
    /// in the consumer TU (calling `after_pch`), while the consumer TU also
    /// instantiates `rec<long>()`. Plain TU, snapshot PCH, and replay PCH must
    /// emit the exact same mangled symbol set.
    #[test]
    fn anon_window_tags_round_trip() {
        let d = scratch("anon_window_tags_rt");
        let main_with_include = r#"#include "h.h"
template <class T> int after_pch(T) { return 5; }
template <class T> int late_take(T x) { return after_pch(x); }
int main() { return from_header() + rec<long>(); }
"#;
        let main_with_pch = r"
template <class T> int after_pch(T) { return 5; }
template <class T> int late_take(T x) { return after_pch(x); }
int main() { return from_header() + rec<long>(); }
";
        std::fs::write(d.join("h.h"), ANON_WINDOW_HEADER).unwrap();
        std::fs::write(d.join("direct.cpp"), main_with_include).unwrap();
        std::fs::write(d.join("consumer.cpp"), main_with_pch).unwrap();

        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        let run = |args: &[&str]| {
            let o = Command::new(&kilnpp)
                .args(args)
                .current_dir(&d)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
            assert!(o.status.success(), "kiln++ {args:?} failed:\n{stderr}");
            stderr
        };

        let build_err = run(&[
            "-std=c++20",
            "-fkiln-pch-snapshot",
            "-v",
            "-x",
            "c++-header",
            "h.h",
            "-o",
            "h.pch",
        ]);
        assert!(
            build_err.contains("': snapshot written"),
            "expected snapshot written:\n{build_err}"
        );
        run(&["-std=c++20", "-S", "-emit-llvm", "direct.cpp", "-o", "direct.ll"]);
        let snap_err = run(&[
            "-std=c++20",
            "-fkiln-pch-snapshot",
            "-v",
            "-include-pch",
            "h.pch",
            "-S",
            "-emit-llvm",
            "consumer.cpp",
            "-o",
            "snap.ll",
        ]);
        assert!(
            snap_err.contains("': snapshot matches; restoring it"),
            "expected snapshot restore:\n{snap_err}"
        );
        run(&[
            "-std=c++20",
            "-fno-kiln-pch-snapshot",
            "-include-pch",
            "h.pch",
            "-S",
            "-emit-llvm",
            "consumer.cpp",
            "-o",
            "replay.ll",
        ]);

        let direct = extract_ir_syms(&d.join("direct.ll"));
        let snap = extract_ir_syms(&d.join("snap.ll"));
        let replay = extract_ir_syms(&d.join("replay.ll"));
        assert_eq!(snap, direct, "snapshot PCH symbols differ from direct compile");
        assert_eq!(replay, direct, "replay PCH symbols differ from direct compile");

        for expected in [
            "_ZZ3recIiEivENUt_1gEv",
            "_Z4takeIZZ3recIiEivENUt_1gEvE1NEiT_",
            "_Z9late_takeIZZ3recIiEivENUt_1gEvE1NEiT_",
            "_Z9after_pchIZZ3recIiEivENUt_1gEvE1NEiT_",
            "_Z2vtIZZ3recIiEivENUt_1gEvE1NE",
            "_Z9after_useIZ3recIiEivE1LEiT_",
            "_ZZ4takeIZZ3recIiEivEN1L1gEvE1NEiT_E2sl",
            "_ZZ3recIlEivENUt_1gEv",
            "_Z4takeIZZ3recIlEivENUt_1gEvE1NEiT_",
            "_Z9late_takeIZZ3recIlEivENUt_1gEvE1NEiT_",
            "_Z9after_pchIZZ3recIlEivENUt_1gEvE1NEiT_",
            "_Z2vtIZZ3recIlEivENUt_1gEvE1NE",
            "_Z9after_useIZ3recIlEivE1LEiT_",
        ] {
            assert!(
                snap.iter().any(|s| s == expected),
                "missing expected symbol {expected} in {snap:#?}"
            );
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-4822 PCH control: an early-resolved `[over.over]` function
    /// template-id inside a template declared in a PCH header preserves its
    /// overload set across PCH snapshot restore and selects the matching
    /// overload in the consumer.
    #[test]
    fn pch_snapshot_preserves_over_over_template_id() {
        let d = scratch("wp4822-over-over-template-id");
        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        std::fs::write(
            d.join("h.h"),
            "namespace A { template<class T> constexpr int f(T) { return 1; } }\n\
             namespace B { template<class T, class U> constexpr int f(T, U) { return 2; } }\n\
             using namespace A;\n\
             using namespace B;\n\
             template<class P, class... Args> constexpr int use(Args... args) {\n\
                 P p = &f<int>;\n\
                 return p(args...);\n\
             }\n",
        )
        .unwrap();
        std::fs::write(
            d.join("consumer.cpp"),
            "static_assert(use<int(*)(int, long)>(1, 2L) == 2);\n\
             static_assert(use<int(*)(int)>(1) == 1);\n",
        )
        .unwrap();
        let build = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let build_err = String::from_utf8_lossy(&build.stderr);
        assert!(build.status.success(), "PCH build failed:\n{build_err}");
        assert!(build_err.contains("': snapshot written"), "expected snapshot:\n{build_err}");

        let use_pch = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-include-pch",
                "h.pch",
                "-fsyntax-only",
                "consumer.cpp",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let use_err = String::from_utf8_lossy(&use_pch.stderr);
        assert!(use_pch.status.success(), "PCH consumer failed:\n{use_err}");
        assert!(
            use_err.contains("': snapshot matches; restoring it"),
            "expected snapshot restore:\n{use_err}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    const WP4832_PCH_H: &str = "\
consteval int ce(int x) { return x; }
namespace A {
  template<class T> constexpr int f(T) { static_assert(sizeof(T) == 0); return 1; }
  template<class T> int rt_f(T) { static_assert(sizeof(T) == 0); return 1; }
  template<class T> int g(T x) { return x + 10; }
  template<class T> constexpr int a(T x) { return ce(x); }
}
namespace B {
  template<class T, class U> constexpr int f(T, U) { return 2; }
  template<class T, class U> int rt_f(T, U) { return 2; }
  template<class T, class U> int g(T x, U y) { return x + int(y) + 20; }
  template<class T, class U> constexpr int a(T, U) { return 2; }
}
using namespace A; using namespace B;
template<class P> constexpr P use_f() { P p = &f<int>; return p; }
template<class P> P use_rt_f() { P p = &rt_f<int>; return p; }
template<class P> P use_g() { P p = &g<int>; return p; }
template<class P> constexpr P use_a() { P p = &a<int>; return p; }
";

    /// WP-4832: retargeting an early-resolved `&f<int>` restored from a PCH
    /// snapshot must not instantiate the early specialization's definition
    /// (constexpr or non-constexpr), while a non-retargeted `&g<int>` is still
    /// odr-used, instantiated, and linked/run cleanly.
    #[test]
    fn pch_snapshot_retargeted_template_id_not_instantiated() {
        let d = scratch("wp4832-over-over-retarget-pch");
        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        std::fs::write(d.join("h.h"), WP4832_PCH_H).unwrap();
        std::fs::write(
            d.join("consumer.cpp"),
            "static_assert(use_f<int(*)(int, long)>()(1, 2L) == 2);\n\
             static_assert(use_a<int(*)(int, long)>()(1, 2L) == 2);\n\
             int main() {\n\
               if (use_f<int(*)(int, long)>()(1, 2L) != 2) return 1;\n\
               if (use_rt_f<int(*)(int, long)>()(1, 2L) != 2) return 2;\n\
               if (use_g<int(*)(int)>()(1) != 11) return 3;\n\
               if (use_g<int(*)(int, long)>()(1, 2L) != 23) return 4;\n\
               if (use_a<int(*)(int, long)>()(1, 2L) != 2) return 5;\n\
               return 0;\n\
             }\n",
        )
        .unwrap();
        std::fs::write(d.join("neg.cpp"), "int main() { return use_f<int(*)(int)>()(1); }\n")
            .unwrap();
        std::fs::write(d.join("neg_imm.cpp"), "auto p = &a<int>;\n").unwrap();

        let build = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let build_err = String::from_utf8_lossy(&build.stderr);
        assert!(build.status.success(), "PCH build failed:\n{build_err}");
        assert!(build_err.contains("': snapshot written"), "expected snapshot:\n{build_err}");

        let link = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-include-pch",
                "h.pch",
                "consumer.cpp",
                "-o",
                "prog",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let link_err = String::from_utf8_lossy(&link.stderr);
        assert!(link.status.success(), "PCH consumer link failed:\n{link_err}");
        assert!(
            link_err.contains("': snapshot matches; restoring it"),
            "expected snapshot restore:\n{link_err}"
        );
        let run = Command::new(d.join("prog")).output().unwrap();
        assert!(run.status.success(), "PCH consumer binary exited with {:?}", run.status);

        // Negative controls: non-retargeted `&f<int>` MUST still instantiate
        // `A::f<int>`, and non-retargeted `&a<int>` escalates to immediate and
        // diagnoses taking the address of an immediate function.
        for (src, needle) in [
            ("neg.cpp", "static assertion failed"),
            ("neg_imm.cpp", "cannot take address of immediate function"),
        ] {
            let neg = Command::new(&kilnpp)
                .args([
                    "-std=c++20",
                    "-fkiln-pch-snapshot",
                    "-include-pch",
                    "h.pch",
                    "-fsyntax-only",
                    src,
                ])
                .current_dir(&d)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let neg_err = String::from_utf8_lossy(&neg.stderr);
            assert!(!neg.status.success(), "expected {src} to fail");
            assert!(neg_err.contains(needle), "expected {needle:?} in {src}:\n{neg_err}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    const WP4841_PCH_H: &str = "\
consteval int ce_auto(int x) { return x; }
namespace A {
  template<class T> constexpr auto h(T) { static_assert(sizeof(T) == 0); return 1; }
  template<class T> auto rt_h(T) { static_assert(sizeof(T) == 0); return 1; }
  template<class T> constexpr auto ok_h(T) { return 1; }
  template<class T> constexpr auto esc_h(T x) { return ce_auto(x); }
}
namespace B {
  template<class T, class U> constexpr auto h(T, U) { return 2; }
  template<class T, class U> auto rt_h(T, U) { return 2; }
  template<class T, class U> constexpr auto ok_h(T, U) { return 2; }
  template<class T, class U> constexpr auto esc_h(T, U) { return 2; }
}
using namespace A; using namespace B;
template<class P> constexpr P use_h() { P p = &h<int>; return p; }
template<class P> P use_rt_h() { P p = &rt_h<int>; return p; }
template<class P> constexpr P use_ok_h() { P p = &ok_h<int>; return p; }
template<class P> constexpr P use_esc_h() { P p = &esc_h<int>; return p; }
";

    /// WP-4841: a deferred function template-id with an undeduced placeholder
    /// return type restored from a PCH snapshot retargets cleanly without
    /// instantiating the early candidate's body (both at top level and inside
    /// a template), while no-target uses still deduce its return type and
    /// diagnose body failures and immediate-function escalation.
    #[test]
    fn pch_snapshot_deduced_return_template_id_retarget() {
        let d = scratch("wp4841-deduced-return-retarget-pch");
        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        std::fs::write(d.join("h.h"), WP4841_PCH_H).unwrap();
        std::fs::write(
            d.join("consumer.cpp"),
            "constexpr int (*hp)(int, long) = &h<int>;\n\
             static_assert(hp(1, 2L) == 2);\n\
             static_assert(use_h<int(*)(int, long)>()(1, 2L) == 2);\n\
             static_assert(use_esc_h<int(*)(int, long)>()(1, 2L) == 2);\n\
             static_assert(use_ok_h<int(*)(int)>()(1) == 1);\n\
             static_assert(use_ok_h<int(*)(int, long)>()(1, 2L) == 2);\n\
             auto ok_p = &ok_h<int>;\n\
             int main() {\n\
               if (hp(1, 2L) != 2) return 1;\n\
               if (use_rt_h<int(*)(int, long)>()(1, 2L) != 2) return 2;\n\
               if (ok_p(1) != 1) return 3;\n\
               if (use_esc_h<int(*)(int, long)>()(1, 2L) != 2) return 4;\n\
               return 0;\n\
             }\n",
        )
        .unwrap();
        std::fs::write(d.join("neg_auto.cpp"), "auto p = &h<int>;\n").unwrap();
        std::fs::write(d.join("neg_imm.cpp"), "auto p = &esc_h<int>;\n").unwrap();

        let build = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let build_err = String::from_utf8_lossy(&build.stderr);
        assert!(build.status.success(), "PCH build failed:\n{build_err}");
        assert!(build_err.contains("': snapshot written"), "expected snapshot:\n{build_err}");

        let link = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-include-pch",
                "h.pch",
                "consumer.cpp",
                "-o",
                "prog",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let link_err = String::from_utf8_lossy(&link.stderr);
        assert!(link.status.success(), "PCH consumer link failed:\n{link_err}");
        assert!(
            link_err.contains("': snapshot matches; restoring it"),
            "expected snapshot restore:\n{link_err}"
        );
        let run = Command::new(d.join("prog")).output().unwrap();
        assert!(run.status.success(), "PCH consumer binary exited with {:?}", run.status);

        for (src, needle) in [
            ("neg_auto.cpp", "static assertion failed"),
            ("neg_imm.cpp", "cannot take address of immediate function"),
        ] {
            let neg = Command::new(&kilnpp)
                .args([
                    "-std=c++20",
                    "-fkiln-pch-snapshot",
                    "-include-pch",
                    "h.pch",
                    "-fsyntax-only",
                    src,
                ])
                .current_dir(&d)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let neg_err = String::from_utf8_lossy(&neg.stderr);
            assert!(!neg.status.success(), "expected {src} to fail");
            assert!(neg_err.contains(needle), "expected {needle:?} in {src}:\n{neg_err}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-4913: dependent constrained placeholder `new`-expressions restored
    /// from a PCH snapshot preserve `ConceptState::new_auto_locs` so
    /// type-constraint argument-list errors report at the `auto` keyword while
    /// satisfaction failures report at the type-constraint.
    #[test]
    fn pch_snapshot_preserves_constrained_new_auto_locs() {
        let d = scratch("wp4913-constrained-new-auto-locs-pch");
        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        let header = "\
template <class T, class U> concept Same = __is_same(T, U);\n\
template <class T> auto make_same(auto x) {\n\
  return new Same<T> auto(x);\n\
}\n\
template <class... Ts> void bad_pack_inst(auto x) {\n\
  auto p = new Same<Ts...> auto(x);\n\
  (void)p;\n\
}\n";
        std::fs::write(d.join("h.h"), header).unwrap();
        std::fs::write(
            d.join("ok.cpp"),
            "int main() {\n\
               int *p = make_same<int>(42);\n\
               int v = *p;\n\
               delete p;\n\
               return v == 42 ? 0 : 1;\n\
             }\n",
        )
        .unwrap();
        std::fs::write(d.join("neg_sat.cpp"), "void f() { (void)make_same<int>(1.0); }\n").unwrap();
        std::fs::write(d.join("neg_arity.cpp"), "void f() { bad_pack_inst<>(1); }\n").unwrap();

        let build = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fclang-compat=22",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let build_err = String::from_utf8_lossy(&build.stderr);
        assert!(build.status.success(), "PCH build failed:\n{build_err}");
        assert!(build_err.contains("': snapshot written"), "expected snapshot:\n{build_err}");

        let link = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fclang-compat=22",
                "-fkiln-pch-snapshot",
                "-v",
                "-include-pch",
                "h.pch",
                "ok.cpp",
                "-o",
                "prog",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let link_err = String::from_utf8_lossy(&link.stderr);
        assert!(link.status.success(), "PCH consumer link failed:\n{link_err}");
        assert!(
            link_err.contains("': snapshot matches; restoring it"),
            "expected snapshot restore:\n{link_err}"
        );
        let run = Command::new(d.join("prog")).output().unwrap();
        assert!(run.status.success(), "PCH consumer binary exited with {:?}", run.status);

        for (src, needle) in [
            ("neg_sat.cpp", "h.h:3:12: error: deduced type 'double' does not satisfy 'Same<int>'"),
            ("neg_arity.cpp", "h.h:6:26: error: too few template arguments for concept 'Same'"),
        ] {
            let neg = Command::new(&kilnpp)
                .args([
                    "-std=c++20",
                    "-fclang-compat=22",
                    "-fkiln-pch-snapshot",
                    "-v",
                    "-include-pch",
                    "h.pch",
                    "-fsyntax-only",
                    src,
                ])
                .current_dir(&d)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let neg_err = String::from_utf8_lossy(&neg.stderr);
            assert!(!neg.status.success(), "expected {src} to fail");
            assert!(
                neg_err.contains("': snapshot matches; restoring it"),
                "expected snapshot restore in {src}:\n{neg_err}"
            );
            assert!(neg_err.contains(needle), "expected {needle:?} in {src}:\n{neg_err}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-4831 PCH control: `&s.sf<int>` (static member function template-id
    /// through an object) inside a template declared in a PCH header preserves
    /// its overload set across PCH snapshot restore and retargets cleanly in
    /// the consumer while keeping base side-effects.
    #[test]
    fn pch_snapshot_preserves_member_template_id_object_address() {
        let d = scratch("wp4831-member-template-id-object-address");
        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        std::fs::write(
            d.join("h.h"),
            "struct S {\n\
                 template<class T> static constexpr int sf(T) { return 1; }\n\
                 template<class T, class U> static constexpr int sf(T, U) { return 2; }\n\
                 template<class T> constexpr int mix2(T) const { return 50; }\n\
                 template<class T, class U> static constexpr int mix2(T, U) { return 60; }\n\
             };\n\
             constexpr S gs{};\n\
             constexpr S make_s(int &n) { ++n; return S{}; }\n\
             template<class P> constexpr P g_obj() { S s{}; P p = &s.sf<int>; return p; }\n\
             template<class P> constexpr P g_ptr() { S s{}; S *sp = &s; P p = &sp->sf<int>; return p; }\n\
             template<class P> constexpr P g_qual() { S s{}; P p = &s.S::sf<int>; return p; }\n\
             template<class P> constexpr P g_global() { P p = &gs.sf<int>; return p; }\n\
             template<class P> constexpr P g_mix2() { S s{}; P p = &s.mix2<int>; return p; }\n\
             template<class P> constexpr int g_se(int a, long b) {\n\
                 int n = 0; P p = &make_s(n).sf<int>; return n * 10 + p(a, b);\n\
             }\n",
        )
        .unwrap();
        std::fs::write(
            d.join("consumer.cpp"),
            "static_assert(g_obj<int(*)(int, long)>()(1, 2L) == 2);\n\
             static_assert(g_obj<int(*)(int)>()(1) == 1);\n\
             static_assert(g_ptr<int(*)(int, long)>()(1, 2L) == 2);\n\
             static_assert(g_qual<int(*)(int, long)>()(1, 2L) == 2);\n\
             static_assert(g_global<int(*)(int, long)>()(1, 2L) == 2);\n\
             static_assert(g_mix2<int(*)(int, long)>()(1, 2L) == 60);\n\
             static_assert(g_se<int(*)(int, long)>(1, 2L) == 12);\n",
        )
        .unwrap();
        let build = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let build_err = String::from_utf8_lossy(&build.stderr);
        assert!(build.status.success(), "PCH build failed:\n{build_err}");
        assert!(build_err.contains("': snapshot written"), "expected snapshot:\n{build_err}");

        let use_pch = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-include-pch",
                "h.pch",
                "-fsyntax-only",
                "consumer.cpp",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let use_err = String::from_utf8_lossy(&use_pch.stderr);
        assert!(use_pch.status.success(), "PCH consumer failed:\n{use_err}");
        assert!(
            use_err.contains("': snapshot matches; restoring it"),
            "expected snapshot restore:\n{use_err}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-4842 (`[temp.arg.general]`, `[namespace.udecl]`): a class template
    /// declared in a PCH header with `using typename T::In;` and an in-class
    /// use of a member template whose default template argument names `In` or
    /// `In::k` preserves its still-dependent default across PCH snapshot
    /// restore and evaluates to the right values on instantiation.
    #[test]
    fn pch_snapshot_preserves_member_template_default_using_typename() {
        let d = scratch("wp4842-member-default-using-typename");
        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        std::fs::write(
            d.join("h.h"),
            "struct Base { struct In { static constexpr int k = 7; using type = short; }; };\n\
             struct Base2 { struct In { static constexpr int k = 100; using type = long long; }; };\n\
             template <class T> struct Box : T {\n\
                 using typename T::In;\n\
                 template <class U, int N = sizeof(U) + In::k> struct MemDep { static constexpr int v = N; };\n\
                 template <class U, int N = sizeof(U) + In::k> static constexpr int fn_dep() { return N; }\n\
                 template <class U, class V = typename In::type> struct TypeDep { static constexpr int v = sizeof(U) + sizeof(V); };\n\
                 template <class U, class V = In> struct DirectDep { using type = V; };\n\
                 static constexpr int w = MemDep<char>::v;\n\
                 static constexpr int w_fn = fn_dep<char>();\n\
                 static constexpr int w_type = TypeDep<char>::v;\n\
                 using direct_t = typename DirectDep<char>::type;\n\
                 int y = MemDep<char>::v;\n\
             };\n",
        )
        .unwrap();
        std::fs::write(
            d.join("consumer.cpp"),
            "static_assert(Box<Base>::w == 8);\n\
             static_assert(Box<Base>::MemDep<char>::v == 8);\n\
             static_assert(Box<Base>::w_fn == 8);\n\
             static_assert(Box<Base>::w_type == 1 + static_cast<int>(sizeof(short)));\n\
             static_assert(__is_same(Box<Base>::direct_t, Base::In));\n\
             constexpr Box<Base> b1{};\n\
             static_assert(b1.y == 8);\n\
             static_assert(Box<Base2>::w == 101);\n\
             static_assert(Box<Base2>::MemDep<char>::v == 101);\n\
             constexpr Box<Base2> b2{};\n\
             static_assert(b2.y == 101);\n",
        )
        .unwrap();
        let build = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-x",
                "c++-header",
                "h.h",
                "-o",
                "h.pch",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let build_err = String::from_utf8_lossy(&build.stderr);
        assert!(build.status.success(), "PCH build failed:\n{build_err}");
        assert!(build_err.contains("': snapshot written"), "expected snapshot:\n{build_err}");

        let use_pch = Command::new(&kilnpp)
            .args([
                "-std=c++20",
                "-fkiln-pch-snapshot",
                "-v",
                "-include-pch",
                "h.pch",
                "-fsyntax-only",
                "consumer.cpp",
            ])
            .current_dir(&d)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let use_err = String::from_utf8_lossy(&use_pch.stderr);
        assert!(use_pch.status.success(), "PCH consumer failed:\n{use_err}");
        assert!(
            use_err.contains("': snapshot matches; restoring it"),
            "expected snapshot restore:\n{use_err}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// WP-5190: PCH snapshot round-trip preserves `inline`, `inline_implied`,
    /// and `constexpr` on instantiated out-of-class static data member
    /// definitions — both pre-instantiated in the PCH and instantiated in the
    /// consumer after restore.
    #[test]
    fn pch_snapshot_preserves_out_of_line_static_member_inline_constexpr() {
        let d = scratch("wp5190-out-of-line-static-member");
        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        std::fs::write(
            d.join("h.h"),
            "template <class T> struct OD { static const int x_od; };\n\
             template <class T> inline const int OD<T>::x_od = 1;\n\
             template <class T> struct TC { static const int x_tc; };\n\
             template <class T> constexpr int TC<T>::x_tc = sizeof(T);\n\
             struct Pair { int a; int b; };\n\
             template <class T> struct SP { static const Pair x_sp; };\n\
             template <class T> constexpr Pair SP<T>::x_sp = {sizeof(T), 2};\n\
             inline int in_pch() { return OD<short>::x_od + TC<short>::x_tc; }\n",
        )
        .unwrap();
        std::fs::write(
            d.join("consumer.cpp"),
            "template const Pair SP<int>::x_sp;\n\
             static_assert(TC<long>::x_tc == sizeof(long));\n\
             static_assert(SP<int>::x_sp.a == sizeof(int) && SP<int>::x_sp.b == 2);\n\
             int from_consumer() { return in_pch() + OD<int>::x_od + TC<long>::x_tc; }\n",
        )
        .unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let pch = format!("h_{}.pch", &compat[compat.len() - 2..]);
            let build = Command::new(&kilnpp)
                .args([
                    "-std=c++20",
                    compat,
                    "-fkiln-pch-snapshot",
                    "-v",
                    "-x",
                    "c++-header",
                    "h.h",
                    "-o",
                    &pch,
                ])
                .current_dir(&d)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let build_err = String::from_utf8_lossy(&build.stderr);
            assert!(build.status.success(), "{compat} PCH build failed:\n{build_err}");
            assert!(
                build_err.contains("': snapshot written"),
                "{compat} expected snapshot:\n{build_err}"
            );

            let use_pch = Command::new(&kilnpp)
                .args([
                    "-std=c++20",
                    compat,
                    "-fkiln-pch-snapshot",
                    "-v",
                    "-include-pch",
                    &pch,
                    "-fsyntax-only",
                    "-fdump-ast=all-files",
                    "consumer.cpp",
                ])
                .current_dir(&d)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let use_err = String::from_utf8_lossy(&use_pch.stderr);
            let dump = String::from_utf8_lossy(&use_pch.stdout);
            assert!(use_pch.status.success(), "{compat} PCH consumer failed:\n{use_err}");
            assert!(
                use_err.contains("': snapshot matches; restoring it"),
                "{compat} expected snapshot restore:\n{use_err}"
            );
            // Both pre-instantiated (in PCH) and consumer-instantiated
            // out-of-class definitions carry `inline` / `inline constexpr`.
            let od_defs: Vec<&str> = dump
                .lines()
                .filter(|l| l.contains("VarDecl ") && l.ends_with(" x_od 'const int' inline cinit"))
                .collect();
            assert!(
                od_defs.len() >= 3,
                "{compat}: expected pattern + OD<short> + OD<int> inline defs, got:\n{od_defs:#?}"
            );
            let tc_defs: Vec<&str> = dump
                .lines()
                .filter(|l| {
                    l.contains("VarDecl ") && l.contains(" x_tc 'const int' inline constexpr cinit")
                })
                .collect();
            assert!(
                tc_defs.len() >= 3,
                "{compat}: expected pattern + TC<short> + TC<long> inline constexpr defs, got:\n{tc_defs:#?}"
            );
            let sp_defs: Vec<&str> = dump
                .lines()
                .filter(|l| {
                    l.contains("VarDecl ")
                        && l.contains(" x_sp 'const Pair' inline constexpr cinit")
                })
                .collect();
            assert!(
                sp_defs.len() >= 2,
                "{compat}: expected pattern + SP<int> inline constexpr defs, got:\n{sp_defs:#?}"
            );
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
