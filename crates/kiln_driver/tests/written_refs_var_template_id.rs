//! WP-5820 (spec/ast.md §18.14.11, "Counted record"): the key of a
//! `constexpr bool D = P<T>;` variable template specialization has a count
//! and an edge to the partial specializations tried for `P`, so a reader's
//! `cert` stays 0 when its own count goes to 0.
//!
//! The answer of every reader below flips with an explicit specialization
//! `Q<int>` behind the base of `Y<int>`, which the keys of the definition do
//! not count. No reader may be certified on either side, for every kind of
//! reader key, and with the variable templates in the unit itself, in a PCH,
//! in a replayed module unit and in a module's declaration image.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::{Command, Stdio};

use kiln_pp::bmi;
use scratch::scratch;

/// `EX` is `export` in a module interface unit and nothing elsewhere. The
/// unit has nothing a declaration image cannot carry.
const DEFS: &str = r"
EX template<class T> concept S = __is_empty(T);
EX template<class T> struct Q {};
SPEC
EX template<class T> struct Y : Q<T> {};
EX template<class T> constexpr bool P = false;
template<class T> requires S<T> constexpr bool P<T> = true;
EX template<class T> constexpr bool D = P<T>;
template<class T> constexpr bool D<T &> = true;
EX template<class T> constexpr bool DQ = false;
template<class T> constexpr bool DQ<T *> = P<T>;
EX template<class T> constexpr bool DX = P<T>;
template<> constexpr bool DX<Y<int>> = true;
EX template<bool B> struct BC { static constexpr bool value = B; };
EX template<bool B, class T = void> struct EI {};
template<class T> struct EI<true, T> { using type = T; };
EX template<class T> concept RSat = D<T>;
EX template<class T> concept RPartialMade = DQ<T *>;
EX template<class T> concept RExplicit = DX<T>;
EX template<class T> constexpr bool RVar = D<T>;
EX template<class T, bool B = D<T>> struct RDflt { static constexpr bool v = B; };
";

/// Readers with a dependent name outside a body, which an image does not
/// carry: in the prefix of a PCH, and in the importer of a module.
const READERS: &str = r"
template<class T> using RAlias = BC<D<T>>;
template<class T> struct RBase : BC<D<T>> {};
template<class T, bool = false> struct RPart { static constexpr int n = 0; };
template<class T> struct RPart<T, D<T>> { static constexpr int n = 1; };
template<class T> struct RExt { bool b[D<T> ? 1 : 2]; };
template<class T, class = typename EI<D<T> || true>::type>
constexpr bool rded(T *) { return true; }
";

/// Reads that make the keys in the prefix or the module already. An image
/// does not carry a checked concept.
const WARM: &str = "constexpr bool warm[] = {RSat<Y<int>>, RVar<Y<int>>};\n";
const MODULE_WARM: &str = "constexpr bool warm = RVar<Y<int>>;\n";

const USE: &str = r"
static_assert(ANSWER RSat<Y<int>>);
static_assert(ANSWER RPartialMade<Y<int>>);
static_assert(RExplicit<Y<int>>);
static_assert(ANSWER RAlias<Y<int>>::value);
static_assert(ANSWER RBase<Y<int>>::value);
static_assert(ANSWER RVar<Y<int>>);
static_assert(ANSWER RDflt<Y<int>>::v);
static_assert(sizeof(RExt<Y<int>>) == SIZE);
static_assert(RPart<Y<int>>::n == PART);
template<class T> concept RDeduced = requires(T *p) { rded(p); };
template<class T> concept RExtent = sizeof(RExt<T>) == SIZE;
static_assert(RDeduced<Y<int>>);
static_assert(RExtent<Y<int>>);
";

/// Reader keys. The first group holds an edge to the key of `D<Y<int>>`; the
/// second is charged itself (of a specialization made from a partial, which
/// has no key, and of an entity extent, which only links a certified key).
const LINKED: [&str; 7] = [
    "sat:RSat@",
    "alias:RAlias@",
    "base-clause:RBase@",
    "partial:RPart@",
    "default:RDflt@",
    "sat:RDeduced@",
    "var-init:RVar@",
];
const CHARGED: [&str; 2] = ["sat:RPartialMade@", "sat:RExtent@"];

fn kiln(dir: &Path, args: &[&str]) -> (String, String) {
    let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "kiln++ {args:?}:\n{err}");
    (String::from_utf8_lossy(&o.stdout).into_owned(), err)
}

/// The key lines (those with a verdict) of `dump` that start with `key` and
/// are about `Y<int>`.
fn verdicts<'a>(dump: &'a str, key: &str) -> Vec<&'a str> {
    dump.lines()
        .filter_map(|l| l.strip_prefix("keys  key="))
        .filter(|l| l.starts_with(key) && l.contains("<Y<int>") && l.contains(" cert="))
        .collect()
}

/// The full check of a dump whose definitions were recorded with keys.
fn check(dump: &str, what: &str) {
    for key in LINKED.iter().chain(&CHARGED) {
        // A variable template key keeps its own count, and so does a reader
        // without an edge.
        let own = usize::from(CHARGED.contains(key) || key.starts_with("var-init:"));
        let lines = verdicts(dump, key);
        assert_eq!(lines.len(), 1, "{what}: {key}\n{dump}");
        let l = lines[0];
        let want = format!(" unaccounted={own}");
        assert!(l.contains(&want) && l.ends_with(" cert=0"), "{what}: want{want} cert=0: {l}");
    }
    let d = verdicts(dump, "var-init:D@");
    // At least its own count: an image does not carry the key of the constraint
    // of `P`, so the edge to it adds more.
    assert!(
        d.len() == 1 && d[0].ends_with(" cert=0") && !d[0].contains(" unaccounted=0"),
        "{what}: {d:?}"
    );
    let edge = dump
        .lines()
        .any(|l| l.starts_with("keys  key=var-init:D@") && l.contains(" delegation=partial:P@"));
    assert!(edge, "{what}: no edge to the partial specialization of P\n{dump}");
    // The partial-made and the explicit specialization have no key; the
    // explicit one is no dependent read, so its reader needs none.
    for key in ["var-init:DQ@", "var-init:DX@"] {
        assert!(verdicts(dump, key).is_empty(), "{what}: unexpected key {key}");
    }
    let x = verdicts(dump, "sat:RExplicit@");
    assert!(x.len() == 1 && x[0].ends_with(" unaccounted=0 cert=1"), "{what}: {x:?}");
}

#[test]
fn readers_stay_uncertified_in_every_input_form() {
    let dir = scratch("wp5820-var-template-id");
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    for (spec, answer, size, part) in
        [("", "", "1", "0"), ("template<> struct Q<int> { int i; };", "!", "2", "1")]
    {
        let defs = DEFS.replace("SPEC", spec);
        let uses = USE.replace("ANSWER ", answer).replace("SIZE", size).replace("PART", part);
        for (warm, module_warm) in [("", ""), (WARM, MODULE_WARM)] {
            let plain = format!("{}{READERS}{warm}", defs.replace("EX ", ""));
            write("p.h", &plain);
            write("direct.cpp", &format!("{plain}{uses}"));
            write(
                "m.cppm",
                &format!("export module m;\n{}{module_warm}", defs.replace("EX ", "export ")),
            );
            write("use.cpp", &uses);
            // A failed match of a partial specialization from a prefix without
            // keys is not part of this test.
            let no_part: String =
                uses.lines().filter(|l| !l.contains("RPart<")).flat_map(|l| [l, "\n"]).collect();
            write("nokeys.cpp", &no_part);
            write("import.cpp", &format!("import m;\n{READERS}{uses}"));
            for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
                let what = |form: &str| {
                    format!("{form} {compat} spec={} warm={}", !spec.is_empty(), !warm.is_empty())
                };
                let base = ["--target=x86_64-unknown-linux-gnu", "-std=c++20", compat];
                let run = |keys: bool, args: &[&str]| {
                    let mut all = base.to_vec();
                    if keys {
                        all.push("-fkiln-written-ref-keys");
                    }
                    all.extend(args);
                    kiln(&dir, &all)
                };
                let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
                let (out, _) = run(true, &[&dump[..], &["direct.cpp"]].concat());
                check(&out, &what("direct"));

                run(true, &["-x", "c++-header", "p.h", "-o", "p.pch"]);
                let pch = [&dump[..], &["-include-pch", "p.pch", "use.cpp"]].concat();
                let (out, _) = run(true, &pch);
                check(&out, &what("pch"));

                let image = ["-fkiln-bmi-image", "-v"];
                run(true, &[&image[..], &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
                // An image of an older version is refused, and the unit is
                // replayed from its source.
                let mut capsule = bmi::read_file(&dir.join("m.pcm")).unwrap();
                let section =
                    capsule.sections.iter_mut().find(|s| s.tag == bmi::SECTION_IMAGE).unwrap();
                let older = kiln_sema::MODULE_IMAGE_VERSION - 1;
                section.bytes[..4].copy_from_slice(&older.to_le_bytes());
                std::fs::write(dir.join("older.pcm"), bmi::write(&capsule)).unwrap();
                for (file, note) in [
                    ("-fmodule-file=m=m.pcm", "imported 'm' from its declaration image"),
                    ("-fmodule-file=m=older.pcm", "replayed 'm'"),
                ] {
                    let (out, err) =
                        run(true, &[&image[..], &dump[..], &[file, "import.cpp"]].concat());
                    assert!(err.contains(note), "{}: {err}", what(note));
                    check(&out, &what(note));
                }

                // Definitions recorded without keys have no `var-init` key
                // to link, and no reader is certified.
                if warm.is_empty() {
                    run(false, &["-x", "c++-header", "p.h", "-o", "nokeys.pch"]);
                    let args = [&dump[..], &["-include-pch", "nokeys.pch", "nokeys.cpp"]].concat();
                    let (out, _) = run(true, &args);
                    assert!(verdicts(&out, "var-init:").is_empty(), "{}\n{out}", what("no keys"));
                    let lines = verdicts(&out, "sat:R");
                    assert!(lines.len() >= 4, "{}\n{out}", what("no keys"));
                    for l in lines {
                        assert!(l.ends_with(" cert=0"), "{}: {l}", what("no keys"));
                    }
                }
            }
        }
    }
}

/// `std::destructible<Y<int>>` on both sides of the flip, with each library
/// that is installed. libstdc++ reads it through two variable templates, so
/// it is never certified.
///
/// KNOWN GAP, to be turned by WP-5834: with libc++ the concept reads
/// `is_nothrow_destructible_v`, whose key does not count the read of the
/// definition of `Y<int>` and its base, so it is `cert=1` on both sides
/// although the answer flips. That is WRONG. The test holds today's result so
/// that a change is seen; WP-5834 makes it `cert=0`.
#[test]
fn std_destructible_over_an_explicit_specialization() {
    let dir = scratch("wp5820-std-destructible");
    std::fs::write(
        dir.join("probe.cpp"),
        "#include <concepts>\nstatic_assert(std::destructible<int>);\n",
    )
    .unwrap();
    for (lib, cert) in [("-stdlib=libstdc++", " cert=0"), ("-stdlib=libc++", " cert=1")] {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            // libc++ warns about an older clang than its own.
            let base = ["-std=c++20", "-w", lib, compat, "-fsyntax-only"];
            let probe =
                Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
                    .args(base)
                    .arg("probe.cpp")
                    .current_dir(&*dir)
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
            if !probe.status.success() {
                eprintln!("SKIP {lib} {compat}: no usable <concepts>");
                continue;
            }
            for (spec, answer) in [("", "!"), ("template<> struct Q<int> { ~Q(); };", "")] {
                let source = format!(
                    "#include <concepts>\n\
                     template<class T> struct Q {{ ~Q() noexcept(false); }};\n\
                     {spec}\n\
                     template<class T> struct Y : Q<T> {{}};\n\
                     static_assert({answer}std::destructible<Y<int>>);\n"
                );
                std::fs::write(dir.join("std.cpp"), source).unwrap();
                let keys = ["-fkiln-written-ref-keys", "-fkiln-dump-written-refs", "std.cpp"];
                let (out, _) = kiln(&dir, &[&base[..], &keys].concat());
                let lines = verdicts(&out, "sat:std::destructible@");
                assert!(
                    lines.len() == 1 && lines[0].ends_with(cert),
                    "{lib} {compat} spec={}: want{cert}: {lines:?}",
                    !spec.is_empty()
                );
            }
        }
    }
}

/// An initializer that only forwards to a concept links its reader to the
/// concept's key (WP-4629) and passes that key's verdict on.
///
/// KNOWN GAP, to be turned by WP-5834: the key of `S` does not count the read
/// of the definition behind the destructor call, so it is `cert=1` on both
/// sides of a flip, and so is every reader below that is linked to it. That
/// is WRONG: the edit is a specialization behind the base of `Y<int>`
/// (`SPEC`) or another base of `Z` (`BASE`). The test holds today's result
/// so that a change is seen; WP-5834 makes these `cert=0`.
///
/// An explicit specialization of `inner` (`INNER`) is not forwarded through,
/// so the readers through `linked` have an edge to its counted key.
#[test]
fn forwarding_to_a_concept_passes_its_verdict_on() {
    const SOURCE: &str = r"
template<class T> concept S = requires(T &t) { { t.~T() } noexcept; };
template<class T> struct Q { ~Q() noexcept(false); };
#ifdef SPEC
template<> struct Q<int> { ~Q(); };
#endif
#ifdef BASE
struct B { ~B(); };
#else
struct B { ~B() noexcept(false); };
#endif
template<class T> struct Y : Q<T> {};
struct Z : B {};
template<class T> constexpr bool inner = S<T>;
#ifdef INNER
template<> constexpr bool inner<Y<int>> = true;
#endif
template<class T> constexpr bool linked = inner<T>;
template<class T> constexpr bool linked2 = (linked<T>);
template<class T> concept L0 = inner<T>;
template<class T> concept L1 = linked<T>;
template<class T> concept L2 = linked2<T>;
bool use[] = {L0<Y<int>>, L1<Y<int>>, L2<Y<int>>, L0<Z>, L1<Z>, L2<Z>};
";
    let dir = scratch("wp5820-forwarding");
    std::fs::write(dir.join("fwd.cpp"), SOURCE).unwrap();
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        // Whether the reader is satisfied for `Y<int>` and for `Z`, and
        // whether the readers through `linked` are certified for `Y<int>`.
        for (mode, y, z, y_linked) in [
            ("-DNONE", false, false, true),
            ("-DSPEC", true, false, true),
            ("-DBASE", false, true, true),
            ("-DINNER", true, false, false),
        ] {
            let args = [
                "-std=c++20",
                compat,
                mode,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "fwd.cpp",
            ];
            let (out, _) = kiln(&dir, &args);
            for reader in ["L0", "L1", "L2"] {
                for (arg, holds, cert) in
                    [("<Y<int>>", y, y_linked || reader == "L0"), ("<Z>", z, true)]
                {
                    let prefix = format!("keys  key=sat:{reader}@");
                    let lines: Vec<&str> = out
                        .lines()
                        .filter(|l| l.starts_with(&prefix) && l.contains(arg))
                        .filter(|l| l.contains(" rows="))
                        .collect();
                    let want = format!(
                        " unaccounted=0{} cert={}",
                        if holds { "" } else { " unsatisfied" },
                        u8::from(cert)
                    );
                    assert!(
                        lines.len() == 1 && lines[0].ends_with(&want),
                        "{compat} {mode} {reader}{arg}: want{want}: {lines:?}"
                    );
                }
            }
        }
    }
}
