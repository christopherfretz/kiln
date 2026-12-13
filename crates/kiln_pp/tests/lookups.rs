//! The lookup log (WP-1403, spec/pp.md "Lookup log", spec/driver.md
//! "Lookup-tolerant search path"): header search records every lookup a
//! prefix makes, and [`LookupLog::check`] repeats them over another
//! search list, naming the first whose result changed.
#![allow(clippy::many_single_char_names, reason = "f(ile system), l(ist), o/s/n (query counts)")]

use std::fmt::Write as _;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std};
use kiln_pp::{
    DirGroup, Found, HeaderFs, HeaderSearch, LookupLog, MemoryFs, PpOptions, Preprocessor,
    PrintOptions, SearchDirOrigin, SearchDirSpec, SearchList, Trust, print_preprocessed,
};
use kiln_source::SourceManager;

fn list(fs: &mut MemoryFs, dirs: &[(&str, DirGroup)]) -> SearchList {
    let specs: Vec<SearchDirSpec> = dirs.iter().map(|&(p, g)| SearchDirSpec::new(p, g)).collect();
    SearchList::build(&specs, true, fs)
}

/// Preprocesses `main` of `fs` over `dirs`, recording; the log.
fn record(fs: MemoryFs, main: &str, dirs: &[(&str, DirGroup)]) -> LookupLog {
    record_with(fs, main, dirs, &["/res"])
}

/// [`record`] with the `--embed-dir`s `embed`.
fn record_with(
    mut fs: MemoryFs,
    main: &str,
    dirs: &[(&str, DirGroup)],
    embed: &[&str],
) -> LookupLog {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let l = list(&mut fs, dirs);
    let main = fs.open(&sm, main).expect("main file");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let mut pp = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx26));
    let embed = embed.iter().map(|&d| d.to_owned()).collect();
    let mut hs = HeaderSearch::new(fs, l).with_embed_dirs(embed);
    hs.record_lookups();
    pp.set_include_resolver(Box::new(hs));
    pp.enter_main_file(main);
    let mut out = String::new();
    print_preprocessed(
        &mut pp,
        PrintOptions { line_markers: false, line_directives: false, ucn_as_utf8: false },
        &mut out,
    );
    let log = pp.take_lookup_log().expect("recorded");
    drop(pp);
    let diags: Vec<String> = sink.take().iter().map(|d| d.message.clone()).collect();
    assert!(
        diags
            .iter()
            .all(|d| d.contains("Clang extension") || d.contains("#include_next in primary")),
        "{diags:?}"
    );
    log
}

/// Repeats `log` over `dirs` on `fs`.
fn check(log: &LookupLog, fs: &mut MemoryFs, dirs: &[(&str, DirGroup)]) -> Result<(), String> {
    let l = list(fs, dirs);
    log.check(&l, &["/res".to_owned()], fs, &|_| false, SAME_CWD)
}

/// The PCH consumer's trust, in the producer's working directory.
const SAME_CWD: Trust = Trust::ProducerMisses { same_cwd: true };

const A: DirGroup = DirGroup::Angled;
const S: DirGroup = DirGroup::System;

/// A prefix that includes `<v.h>` (found in `/a`), `"q.h"` (beside it),
/// asks `__has_include(<opt.h>)` (missing) and `#include_next`s from
/// `/a/n.h` into `/b/n.h`.
fn tree() -> MemoryFs {
    MemoryFs::new()
        .with_file(
            "/p/h.h",
            "#include <v.h>\n#include \"q.h\"\n#if __has_include(<opt.h>)\n#endif\n#include <n.h>\n",
        )
        .with_file("/p/q.h", "int q;\n")
        .with_file("/a/v.h", "int v;\n")
        .with_file("/a/n.h", "#include_next <n.h>\n")
        .with_file("/b/n.h", "int n;\n")
        .with_dir("/extra")
        .with_dir("/shadow")
}

const DIRS: &[(&str, DirGroup)] = &[("/a", A), ("/b", A)];

#[test]
fn records_each_lookup_once() {
    let log = record(tree(), "/p/h.h", DIRS);
    let names: Vec<&str> = log.lookups.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["v.h", "q.h", "opt.h", "n.h", "n.h"]);
    assert!(log.absolute());
    // The same list repeats cleanly.
    assert_eq!(check(&log, &mut tree(), DIRS), Ok(()));
}

#[test]
fn added_and_reordered_directories_restore() {
    let log = record(tree(), "/p/h.h", DIRS);
    // An unrelated directory, before or after.
    assert_eq!(check(&log, &mut tree(), &[("/extra", A), ("/a", A), ("/b", A)]), Ok(()));
    assert_eq!(check(&log, &mut tree(), &[("/a", A), ("/b", A), ("/extra", A)]), Ok(()));
    // A harmless reorder: `/extra` and `/shadow` hold nothing the prefix
    // asks for.
    let mut fs = tree();
    assert_eq!(
        check(&log, &mut fs, &[("/shadow", A), ("/a", A), ("/extra", A), ("/b", A)]),
        Ok(())
    );
}

#[test]
fn shadowing_refuses() {
    let log = record(tree(), "/p/h.h", DIRS);
    let mut fs = tree().with_file("/shadow/v.h", "int w;\n");
    assert_eq!(
        check(&log, &mut fs, &[("/shadow", A), ("/a", A), ("/b", A)]),
        Err("lookup of <v.h> now finds '/shadow/v.h' (was '/a/v.h')".to_owned())
    );
    // Swapping the two directories of the `#include_next` pair changes
    // what `<n.h>` finds.
    assert_eq!(
        check(&log, &mut tree(), &[("/b", A), ("/a", A)]),
        Err("lookup of <n.h> now finds '/b/n.h' (was '/a/n.h')".to_owned())
    );
}

#[test]
fn has_include_that_now_succeeds_refuses() {
    let log = record(tree(), "/p/h.h", DIRS);
    let mut fs = tree().with_file("/extra/opt.h", "\n");
    assert_eq!(
        check(&log, &mut fs, &[("/a", A), ("/b", A), ("/extra", A)]),
        Err("lookup of <opt.h> now finds '/extra/opt.h' (was not found)".to_owned())
    );
}

#[test]
fn isystem_against_i_refuses() {
    let log = record(tree(), "/p/h.h", DIRS);
    assert_eq!(
        check(&log, &mut tree(), &[("/a", S), ("/b", A)]),
        Err("lookup of <v.h> now finds '/a/v.h' as a system header (was a user header)".to_owned())
    );
}

#[test]
fn include_next_needs_its_directory() {
    let log = record(tree(), "/p/h.h", DIRS);
    // Without `/b` the first `<n.h>` still finds `/a/n.h`; its
    // `#include_next` now finds nothing.
    assert_eq!(
        check(&log, &mut tree(), &[("/a", A)]),
        Err("lookup of #include_next <n.h> now finds nothing (was '/b/n.h')".to_owned())
    );
}

#[test]
fn quoted_and_after_groups() {
    let fs = MemoryFs::new()
        .with_file("/p/h.h", "#include \"cfg.h\"\n#include <late.h>\n")
        .with_file("/q/cfg.h", "\n")
        .with_file("/late/late.h", "\n")
        .with_dir("/extra");
    let dirs = &[("/q", DirGroup::Quoted), ("/late", DirGroup::After)];
    let log = record(fs.clone(), "/p/h.h", dirs);
    let mut f = fs.clone();
    assert_eq!(
        check(&log, &mut f, &[("/extra", A), ("/q", DirGroup::Quoted), ("/late", DirGroup::After)]),
        Ok(())
    );
    // `-iquote` dropped: `"cfg.h"` is not found.
    let mut f = fs.clone();
    assert_eq!(
        check(&log, &mut f, &[("/late", DirGroup::After)]),
        Err("lookup of \"cfg.h\" now finds nothing (was '/q/cfg.h')".to_owned())
    );
    // `-idirafter` turned into `-I`: the same file, now a user header.
    let mut f = fs;
    assert_eq!(
        check(&log, &mut f, &[("/q", DirGroup::Quoted), ("/late", A)]),
        Err("lookup of <late.h> now finds '/late/late.h' as a user header (was a system header)"
            .to_owned())
    );
}

#[test]
fn embed_lookups_are_repeated() {
    let fs = MemoryFs::new()
        .with_file("/p/h.h", "const char d[] = {\n#embed <d.bin>\n};\n")
        .with_file("/res/d.bin", "Z")
        .with_dir("/extra");
    let log = record(fs.clone(), "/p/h.h", &[]);
    // WP-2829: the `--embed-dir` list is in the log, and the hit names
    // its position there.
    assert_eq!(log.embed_dir_names(), ["/res"]);
    assert_eq!(log.lookups[0].found, Found::EmbedDir { index: 0 });
    assert!(log.tried(&log.lookups[0]).is_empty());
    let mut f = fs.clone();
    assert_eq!(check(&log, &mut f, &[("/extra", A)]), Ok(()));
    let mut f = fs;
    let l = list(&mut f, &[]);
    f.add_file("/other/d.bin", b"Y");
    assert_eq!(
        log.check(&l, &["/other".to_owned(), "/res".to_owned()], &mut f, &|_| false, SAME_CWD),
        Err("lookup of #embed <d.bin> now finds '/other/d.bin' (was '/res/d.bin')".to_owned())
    );
}

/// WP-2829 ([cpp.embed]/3, spec/pp.md "Lookup log"): the `--embed-dir`
/// list is recorded, and each `#embed` / `__has_embed` lookup names what
/// it tried before its result: a `"..."` name beside its includer tries
/// nothing before, one in the first `--embed-dir` tries the includer's
/// and the working directory, `<...>` in the second tries the first, and
/// a miss tries everything. `check` repeats them from the log, not asking
/// again where the producer missed when that is trusted.
#[test]
fn embed_dirs_and_tries_are_logged() {
    let main = "const char a[] = {\n#embed \"near.bin\"\n};\n\
                const char b[] = {\n#embed <two.bin>\n};\n\
                #if __has_embed(\"none.bin\")\n#endif\n\
                const char c[] = {\n#embed \"one.bin\"\n};\n";
    let fs = MemoryFs::new()
        .with_file("/p/h.h", main)
        .with_file("/p/near.bin", "N")
        .with_file("/e1/one.bin", "1")
        .with_file("/e2/two.bin", "2");
    let log = record_with(fs.clone(), "/p/h.h", &[], &["/e1", "/e2"]);
    assert_eq!(log.embed_dir_names(), ["/e1", "/e2"]);
    let got: Vec<(&str, &Found, Vec<&str>)> =
        log.lookups.iter().map(|l| (l.name.as_str(), &l.found, log.tried(l))).collect();
    let near = Found::Embed { path: "/p/near.bin".to_owned() };
    assert_eq!(
        got,
        [
            ("near.bin", &near, vec![]),
            ("two.bin", &Found::EmbedDir { index: 1 }, vec!["/e1"]),
            ("none.bin", &Found::Missing, vec!["/p", ".", "/e1", "/e2"]),
            ("one.bin", &Found::EmbedDir { index: 0 }, vec!["/p", "."]),
        ]
    );
    assert!(log.absolute() && log.validate().is_ok());
    let embed = ["/e1".to_owned(), "/e2".to_owned()];
    let l = list(&mut fs.clone(), &[]);
    // Unchanged: only the three hits are asked; the misses are trusted.
    let mut f = fs.clone();
    let before = f.queries();
    assert_eq!(log.check(&l, &embed, &mut f, &|_| false, SAME_CWD), Ok(()));
    let (o, s, n) = f.queries();
    assert_eq!((o - before.0) + (s - before.1) + (n - before.2), 3);
    // A `two.bin` that appears in `/e1` is a producer's miss: trusted, it
    // is not asked; trusting nothing, it is found.
    let mut f = fs.clone().with_file("/e1/two.bin", "X");
    assert_eq!(log.check(&l, &embed, &mut f, &|_| false, SAME_CWD), Ok(()));
    assert_eq!(
        log.check(&l, &embed, &mut f, &|_| false, Trust::Nothing),
        Err("lookup of #embed <two.bin> now finds '/e1/two.bin' (was '/e2/two.bin')".to_owned())
    );
    // A consumer whose `--embed-dir` list lacks `/e2`, or now has
    // `none.bin` in one of its directories.
    let mut f = fs.clone();
    assert_eq!(
        log.check(&l, &["/e1".to_owned()], &mut f, &|_| false, SAME_CWD),
        Err("lookup of #embed <two.bin> now finds nothing (was '/e2/two.bin')".to_owned())
    );
    let mut f = fs.clone().with_file("/e3/none.bin", "?");
    let more = ["/e1".to_owned(), "/e2".to_owned(), "/e3".to_owned()];
    assert_eq!(
        log.check(&l, &more, &mut f, &|_| false, SAME_CWD),
        Err("lookup of #embed \"none.bin\" now finds '/e3/none.bin' (was not found)".to_owned())
    );
    // A decoded log whose hit is past its list is refused.
    let mut bad = log.clone();
    bad.embed_dirs.pop();
    assert_eq!(bad.validate(), Err("its lookup log names --embed-dir 1 of 1".to_owned()));
}

/// The absolute names of [`absolute_tree`]'s `/p/h.h`, each form found
/// and not found.
const ABS_MAIN: &str = "\
#include \"/abs/inc.h\"
#include </abs/ang.h>
#if __has_include(\"/abs/gone.h\") || __has_include(</abs/inc.h>)
#endif
#include_next \"/abs/nx.h\"
#if __has_include_next(\"/abs/gone.h\")
#endif
#include <n.h>
const char d[] = {
#embed \"/abs/d.bin\"
};
#if __has_embed(</abs/none.bin>)
#endif
";

/// A tree whose `/p/h.h` looks up absolute names in every form: found
/// (`/abs/inc.h`, `/abs/ang.h`, `/abs/nx.h`, `/abs/d.bin`) and not
/// (`/abs/gone.h`, `/abs/none.bin`); `/a/n.h` asks
/// `__has_include_next` of a name that exists, which continues after
/// `/a` and so finds nothing without asking.
fn absolute_tree() -> MemoryFs {
    MemoryFs::new()
        .with_file("/p/h.h", ABS_MAIN)
        .with_file("/abs/inc.h", "\n")
        .with_file("/abs/ang.h", "\n")
        .with_file("/abs/nx.h", "\n")
        .with_file("/abs/d.bin", "Z")
        .with_file("/a/n.h", "#if __has_include_next(\"/abs/inc.h\")\n#error found\n#endif\n")
        .with_dir("/extra")
}

/// WP-2620 (spec/pp.md "Lookup log", [cpp.include]/2, [cpp.cond]/5,
/// [cpp.embed]): every lookup of an absolute name is recorded, found or
/// not, with the name as written, and repeated by `check` and
/// `check_absolute`: a name that appears, one that goes, or one that
/// becomes a directory is a difference, under any trust.
#[test]
fn absolute_names_are_recorded_and_repeated() {
    use kiln_pp::{Found, LookupForm};
    let dirs: &[(&str, DirGroup)] = &[("/a", A)];
    let log = record(absolute_tree(), "/p/h.h", dirs);
    let abs: Vec<(&str, LookupForm, bool, &Found)> = log
        .lookups
        .iter()
        .filter(|l| l.name.starts_with('/'))
        .map(|l| (l.name.as_str(), l.form, l.angled, &l.found))
        .collect();
    let embed = |p: &str| Found::Embed { path: p.to_owned() };
    let (inc, next, emb) = (LookupForm::Include, LookupForm::Next, LookupForm::Embed);
    let (miss, hit) = (Found::Missing, Found::Absolute);
    assert_eq!(
        abs,
        [
            ("/abs/inc.h", inc, false, &hit),
            ("/abs/ang.h", inc, true, &hit),
            ("/abs/gone.h", inc, false, &miss),
            ("/abs/inc.h", inc, true, &hit),
            ("/abs/nx.h", inc, false, &hit),
            ("/abs/inc.h", next, false, &miss),
            ("/abs/d.bin", emb, false, &embed("/abs/d.bin")),
            ("/abs/none.bin", emb, true, &miss),
        ]
    );
    // No includer's directory; only the `_next` continuing after `/a`
    // names a directory.
    for l in log.lookups.iter().filter(|l| l.name.starts_with('/')) {
        assert_eq!(l.includer, None, "{l:?}");
        assert_eq!(l.after.is_some(), l.form == next, "{l:?}");
    }
    assert!(log.absolute());
    assert_eq!(log.validate(), Ok(()));
    // Unchanged: every check answers so, over another list too.
    assert_eq!(check(&log, &mut absolute_tree(), dirs), Ok(()));
    assert_eq!(check(&log, &mut absolute_tree(), &[("/extra", A), ("/a", A)]), Ok(()));
    assert_eq!(log.check_absolute(&mut absolute_tree(), &|_| false), Ok(()));

    // Each change, under each check.
    let without = |gone: &str| {
        let mut fs = MemoryFs::new();
        for (p, t) in [
            ("/p/h.h", ABS_MAIN),
            ("/abs/inc.h", "\n"),
            ("/abs/ang.h", "\n"),
            ("/abs/nx.h", "\n"),
            ("/abs/d.bin", "Z"),
            ("/a/n.h", "\n"),
        ] {
            if p != gone {
                fs.add_file(p, t.as_bytes());
            }
        }
        fs.with_dir("/extra")
    };
    let cases: Vec<(MemoryFs, &str)> = vec![
        (
            absolute_tree().with_file("/abs/gone.h", "\n"),
            "lookup of \"/abs/gone.h\" now finds '/abs/gone.h' (was not found)",
        ),
        (
            absolute_tree().with_file("/abs/none.bin", ""),
            "lookup of #embed </abs/none.bin> now finds '/abs/none.bin' (was not found)",
        ),
        (without("/abs/inc.h"), "lookup of \"/abs/inc.h\" now finds nothing (was '/abs/inc.h')"),
        (without("/abs/ang.h"), "lookup of </abs/ang.h> now finds nothing (was '/abs/ang.h')"),
        (without("/abs/nx.h"), "lookup of \"/abs/nx.h\" now finds nothing (was '/abs/nx.h')"),
        (
            without("/abs/d.bin"),
            "lookup of #embed \"/abs/d.bin\" now finds nothing (was '/abs/d.bin')",
        ),
        (
            absolute_tree().with_dir("/abs/gone.h"),
            "lookup of \"/abs/gone.h\" now finds '/abs/gone.h' (was not found)",
        ),
    ];
    for (i, (fs, why)) in cases.into_iter().enumerate() {
        // A directory at a missing name is still no header: unchanged.
        let why = if i == 6 { None } else { Some(why.to_owned()) };
        let l = list(&mut fs.clone(), dirs);
        for trust in [SAME_CWD, Trust::ProducerMisses { same_cwd: false }, Trust::Nothing] {
            let got = log.check(&l, &["/res".to_owned()], &mut fs.clone(), &|_| false, trust);
            assert_eq!(got.err(), why, "{trust:?}");
        }
        assert_eq!(log.check_absolute(&mut fs.clone(), &|_| false).err(), why);
    }
    // A known file is not asked about: `check_absolute` of an unchanged
    // tree whose hits are all known asks only the two misses.
    let mut f = absolute_tree();
    let before = f.queries();
    let known = |p: &str| p.starts_with("/abs/") && !p.contains("gone") && !p.contains("none");
    assert_eq!(log.check_absolute(&mut f, &known), Ok(()));
    let (o, s, n) = f.queries();
    assert_eq!((o - before.0) + (s - before.1) + (n - before.2), 2);
}

/// Known files and repeated names cost no queries; many misses in one
/// directory read it once (header search's listing).
#[test]
fn queries_are_bounded() {
    let mut fs = MemoryFs::new().with_file("/p/h.h", "").with_dir("/a");
    let mut text = String::new();
    for i in 0..40 {
        let name = format!("f{i}.h");
        fs.add_file(&format!("/a/{name}"), b"\n");
        let _ = writeln!(text, "#include <{name}>");
    }
    fs.add_file("/p/h.h", text.as_bytes());
    let empty: Vec<String> = (0..20).map(|i| format!("/e{i}")).collect();
    let mut f = fs.clone();
    for d in &empty {
        f = f.with_dir(d);
    }
    let log = record(fs, "/p/h.h", &[("/a", A)]);
    let mut dirs: Vec<(&str, DirGroup)> = empty.iter().map(|d| (d.as_str(), A)).collect();
    dirs.push(("/a", A));
    let l = list(&mut f, &dirs);
    let before = f.queries();
    // Every hit known: only the 20 empty directories are asked, each
    // read once after its first misses.
    let known = |p: &str| p.starts_with("/a/");
    assert_eq!(log.check(&l, &[], &mut f, &known, SAME_CWD), Ok(()));
    let (o, s, n) = f.queries();
    let (o, s, n) = (o - before.0, s - before.1, n - before.2);
    assert!(o + s <= 20 * 4 + 1, "({o}, {s}, {n})");
    assert!(n <= 20, "({o}, {s}, {n})");
}

/// A directory the producer's lookup already searched (before its
/// result) is not asked again: one new directory costs only its own
/// misses, however long the producer's list.
#[test]
fn producer_misses_are_not_asked_again() {
    let mut fs = MemoryFs::new().with_dir("/a").with_dir("/extra");
    let mut text = String::new();
    let mut dirs: Vec<String> = (0..10).map(|i| format!("/s{i}")).collect();
    for d in &dirs {
        fs = fs.with_dir(d);
    }
    for i in 0..40 {
        fs.add_file(&format!("/a/f{i}.h"), b"\n");
        let _ = writeln!(text, "#include <f{i}.h>\n#if __has_include(<g{i}.h>)\n#endif");
    }
    fs.add_file("/p/h.h", text.as_bytes());
    dirs.push("/a".to_owned());
    let specs: Vec<(&str, DirGroup)> = dirs.iter().map(|d| (d.as_str(), A)).collect();
    let log = record(fs.clone(), "/p/h.h", &specs);
    let mut consumer = vec![("/extra", A)];
    consumer.extend(specs.iter().copied());
    let l = list(&mut fs, &consumer);
    let before = fs.queries();
    let known = |p: &str| p.starts_with("/a/");
    assert_eq!(log.check(&l, &[], &mut fs, &known, SAME_CWD), Ok(()));
    let (o, s, n) = fs.queries();
    let (o, s, n) = (o - before.0, s - before.1, n - before.2);
    // `/extra` misses four times and is then listed; the `__has_include`
    // misses in `/a` (searched by the producer to the end) are not asked.
    assert!(o + s <= 4, "({o}, {s}, {n})");
    assert!(n <= 1, "({o}, {s}, {n})");
    // From another working directory a relative list is asked again;
    // an absolute one is not.
    let before = fs.queries();
    assert_eq!(
        log.check(&l, &[], &mut fs, &known, Trust::ProducerMisses { same_cwd: false }),
        Ok(())
    );
    let (o, s, _) = fs.queries();
    assert!(o + s - before.0 - before.1 <= 4);
}

/// splitmix64, for [`hostile_logs_are_validated_and_repeat_without_panic`].
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// WP-1396 (spec/snap.md "Threat model"): a log read from a damaged or
/// crafted PCH. [`LookupLog::validate`] refuses any index out of range,
/// and repeating a log that passes it never panics or hangs, whatever its
/// names and directories hold: empty, `.`, `..`, absolute, NUL, non-ASCII,
/// separators only, very long ([cpp.include]/7).
#[test]
#[allow(clippy::too_many_lines)]
fn hostile_logs_are_validated_and_repeat_without_panic() {
    use kiln_pp::{Characteristic, Found, Lookup, LookupForm};
    let deep = "x/".repeat(1 << 15);
    let strings: Vec<String> = [
        "",
        ".",
        "..",
        "/",
        "//",
        "../../etc/passwd",
        "/abs/v.h",
        "v.h",
        "n.h",
        "a\0b",
        "\0",
        "\u{e9}/\u{fc}.h",
        "a/",
        "/a",
        "/a/",
        "./v.h",
        "q.h/..",
        &deep,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let forms = [LookupForm::Include, LookupForm::Next, LookupForm::Embed];
    let chars = [Characteristic::User, Characteristic::System, Characteristic::ExternCSystem];
    let mut rng = Rng(0x1396);
    let (mut valid, mut refused) = (0, 0);
    for _ in 0..3000 {
        let ndirs = rng.below(5);
        let dirs: Vec<String> =
            (0..ndirs).map(|_| strings[rng.below(strings.len())].clone()).collect();
        // Mostly in range, sometimes not (one past, or far past).
        let idx = |rng: &mut Rng| -> u32 {
            match rng.below(8) {
                0 => ndirs as u32,
                1 => u32::MAX,
                _ if ndirs == 0 => 0,
                _ => rng.below(ndirs) as u32,
            }
        };
        let dir_list: Vec<u32> = (0..rng.below(4)).map(|_| idx(&mut rng)).collect();
        let angled_start =
            if rng.below(8) == 0 { u32::MAX } else { rng.below(dir_list.len() + 1) as u32 };
        let lookups: Vec<Lookup> = (0..rng.below(6))
            .map(|_| {
                let found = match rng.below(5) {
                    0 => Found::Missing,
                    1 => Found::Includer,
                    2 => Found::Dir { dir: idx(&mut rng), characteristic: chars[rng.below(3)] },
                    3 => Found::Absolute,
                    _ => Found::Embed { path: strings[rng.below(strings.len())].clone() },
                };
                Lookup {
                    name: strings[rng.below(strings.len())].clone(),
                    form: forms[rng.below(3)],
                    angled: rng.below(2) == 0,
                    includer: (rng.below(2) == 0).then(|| idx(&mut rng)),
                    after: (rng.below(2) == 0).then(|| idx(&mut rng)),
                    found,
                    skipped_probe: rng.below(2) == 0,
                }
            })
            .collect();
        let log = LookupLog {
            dirs,
            lookups,
            list_origins: vec![SearchDirOrigin::User; dir_list.len()],
            list: dir_list,
            angled_start,
            embed_dirs: Vec::new(),
            dropped: Vec::new(),
        };
        if log.validate().is_err() {
            refused += 1;
        } else {
            valid += 1;
        }
        // Repeated over the tree with or without validation: an answer,
        // never a panic (each query is a map lookup: no hang).
        let mut fs = tree();
        let _ = check(&log, &mut fs, DIRS);
        let l = list(&mut fs, DIRS);
        let _ = log.check_same_list(&l, &[], &mut fs, &|_| false);
        let _ = log.check_absolute(&mut fs, &|_| false);
        let _ = log.absolute();
    }
    assert!(valid > 500 && refused > 500, "valid {valid}, refused {refused}");
    // Each out-of-range index is named.
    let one = |f: &dyn Fn(&mut LookupLog)| {
        let mut log = record(tree(), "/p/h.h", DIRS);
        assert_eq!(log.validate(), Ok(()));
        f(&mut log);
        log.validate().expect_err("out of range")
    };
    let n = record(tree(), "/p/h.h", DIRS).dirs.len() as u32;
    assert!(one(&|l| l.list.push(n)).contains("search list"));
    assert!(one(&|l| l.angled_start = l.list.len() as u32 + 1).contains("<...>"));
    assert!(one(&|l| l.lookups[0].includer = Some(n)).contains("includer"));
    assert!(one(&|l| l.lookups[0].after = Some(u32::MAX)).contains("include_next"));
    assert!(
        one(&|l| l.lookups[0].found = Found::Dir { dir: n, characteristic: Characteristic::User })
            .contains("result")
    );
}

/// `Trust::Nothing` (a log replayed under another view of the file
/// system): every directory before a result is asked again, so a file
/// that appeared in a directory the producer missed in is found, where
/// `Trust::ProducerMisses` (which does not ask) answers "unchanged";
/// listings keep the cost to a few queries per directory.
#[test]
fn trust_nothing_asks_every_directory_again() {
    let mut fs = MemoryFs::new().with_dir("/a").with_dir("/b");
    let mut text = String::new();
    for i in 0..20 {
        fs.add_file(&format!("/b/f{i}.h"), b"\n");
        let _ = writeln!(text, "#include <f{i}.h>");
    }
    fs.add_file("/p/h.h", text.as_bytes());
    let dirs = [("/a", A), ("/b", A)];
    let log = record(fs.clone(), "/p/h.h", &dirs);
    let l = list(&mut fs, &dirs);
    assert_eq!(log.check(&l, &[], &mut fs, &|_| false, Trust::Nothing), Ok(()));
    fs.add_file("/a/f7.h", b"\n");
    assert_eq!(log.check(&l, &[], &mut fs, &|_| false, SAME_CWD), Ok(()));
    let before = fs.queries();
    assert_eq!(
        log.check(&l, &[], &mut fs, &|_| false, Trust::Nothing),
        Err("lookup of <f7.h> now finds '/a/f7.h' (was '/b/f7.h')".to_owned())
    );
    let (o, s, n) = fs.queries();
    assert!(o + s - before.0 - before.1 <= 4 + 8 + 2, "({o}, {s}, {n})");
}

/// WP-4218: `SearchDirOrigin` flows from `SearchDirSpec` into realized
/// `SearchDir` entries and into `LookupLog::list_origins` (one per `list`
/// entry), keeping the system entry's origin when a user `-I` duplicates it.
#[test]
fn search_dir_origins_carried_into_list_and_lookup_log() {
    let mut fs = MemoryFs::new()
        .with_dir("/q")
        .with_dir("/u")
        .with_dir("/cxx")
        .with_dir("/res/include-clang22")
        .with_dir("/res/include")
        .with_dir("/sys")
        .with_dir("/ext");
    fs.add_file("/main.cpp", b"int x;\n");
    let specs = [
        // User `-I /ext` duplicates the later toolchain ExternCSystem `/ext`:
        // clang drops the user entry and keeps the system one (with its origin).
        SearchDirSpec::new("/ext", DirGroup::Angled),
        SearchDirSpec::new("/u", DirGroup::Angled),
        SearchDirSpec::new("/q", DirGroup::Quoted),
        SearchDirSpec::of_toolchain("/cxx", DirGroup::System, SearchDirOrigin::CxxStdlib),
        SearchDirSpec::of_toolchain(
            "/res/include-clang22",
            DirGroup::System,
            SearchDirOrigin::ResourceDir,
        ),
        SearchDirSpec::of_toolchain("/res/include", DirGroup::System, SearchDirOrigin::ResourceDir),
        SearchDirSpec::of_toolchain("/sys", DirGroup::System, SearchDirOrigin::System),
        SearchDirSpec::of_toolchain(
            "/ext",
            DirGroup::ExternCSystem,
            SearchDirOrigin::ExternCSystem,
        ),
    ];
    let sl = SearchList::build(&specs, true, &mut fs);
    let expected = [
        ("/q", SearchDirOrigin::User),
        ("/u", SearchDirOrigin::User),
        ("/cxx", SearchDirOrigin::CxxStdlib),
        ("/res/include-clang22", SearchDirOrigin::ResourceDir),
        ("/res/include", SearchDirOrigin::ResourceDir),
        ("/sys", SearchDirOrigin::System),
        ("/ext", SearchDirOrigin::ExternCSystem),
    ];
    let got_list: Vec<(&str, SearchDirOrigin)> =
        sl.dirs().iter().map(|d| (d.path.as_str(), d.origin)).collect();
    assert_eq!(got_list, expected);

    let sm = SourceManager::new();
    let main = fs.open(&sm, "/main.cpp").unwrap();
    let mut hs = HeaderSearch::new(fs, sl);
    hs.record_lookups();
    let int = Interner::new();
    let sink = MemorySink::new();
    let diag_opts = DiagOptions::default();
    let diag = DiagEngine::new(&sm, &diag_opts, sink);
    let mut pp = Preprocessor::new(&sm, &diag, &int, PpOptions::new(Std::Cxx20));
    pp.set_include_resolver(Box::new(hs));
    pp.enter_main_file(main);
    let mut out = String::new();
    print_preprocessed(
        &mut pp,
        PrintOptions { line_markers: false, line_directives: false, ucn_as_utf8: false },
        &mut out,
    );
    let log = pp.take_lookup_log().expect("lookup log");
    assert_eq!(log.validate(), Ok(()));
    assert_eq!(log.list.len(), log.list_origins.len());
    let got_log: Vec<(&str, SearchDirOrigin)> = log
        .list
        .iter()
        .zip(&log.list_origins)
        .map(|(&idx, &origin)| (log.dirs[idx as usize].as_str(), origin))
        .collect();
    assert_eq!(got_log, expected);
    // Validation rejects a length mismatch between `list` and `list_origins`.
    let mut bad = log;
    bad.list_origins.pop();
    assert!(bad.validate().expect_err("length mismatch").contains("search-list origins"));
}

/// WP-5181: `HeaderSearch::probe_skipped` records skipped-group `HeaderName`
/// probes (quoted, angled, `#include_next`, `#import`, `#embed`, absolute) in
/// `LookupLog` without opening target files, so `LookupLog` changes if and
/// only if a probe's resolution changes.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5181_probe_skipped_records_in_lookup_log_without_opening() {
    use kiln_pp::{LookupForm, SkippedIncResolution};
    use kiln_source::FileOrigin;

    let run = |mut fs: MemoryFs,
               resolve_skipped: bool|
     -> (LookupLog, u32, Vec<(String, bool, FileOrigin)>) {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let specs = [
            SearchDirSpec::new("/q", DirGroup::Quoted),
            SearchDirSpec::new("/d1", DirGroup::Angled),
            SearchDirSpec::new("/d2", DirGroup::Angled),
            SearchDirSpec::new("/d3", DirGroup::Angled),
        ];
        let sl = SearchList::build(&specs, true, &mut fs);
        let main = fs.open(&sm, "/p/main.cpp").expect("main file");
        let opens_after_main = fs.queries().0;
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_resolve_skipped = resolve_skipped;
        let mut hs = HeaderSearch::new(fs, sl).with_embed_dirs(vec!["/emb".to_owned()]);
        hs.record_lookups();
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(hs));
        pp.enter_main_file(main);
        let mut out = String::new();
        print_preprocessed(
            &mut pp,
            PrintOptions { line_markers: false, line_directives: false, ucn_as_utf8: false },
            &mut out,
        );
        assert_eq!(engine.error_count(), 0);
        let skipped_states: Vec<(String, bool, FileOrigin)> = pp
            .record()
            .unwrap()
            .skipped_inclusions()
            .iter()
            .filter_map(|s| {
                let SkippedIncResolution::Found(fid) = s.resolution else { return None };
                Some((sm.file_name(fid).to_owned(), sm.is_loaded(fid), sm.file_origin(fid)))
            })
            .collect();
        let log = pp.take_lookup_log().expect("lookup log");
        assert_eq!(log.validate(), Ok(()));
        // Count loaded files beyond main + live-included `/d1/chain.h` (total 2).
        let loaded_count = sm.file_ids().filter(|&f| sm.is_loaded(f)).count() as u32;
        assert!(opens_after_main >= 1);
        (log, loaded_count, skipped_states)
    };

    let base_fs = || {
        MemoryFs::new()
            .with_file(
                "/p/main.cpp",
                "\
#include \"chain.h\"
#if 0
#include \"quoted.h\"
#include <angled.h>
#import \"imp.h\"
#include \"/abs/only.h\"
#embed <res.bin>
#endif
int ok = 1;
",
            )
            .with_file("/d1/chain.h", "#if 0\n#include_next \"chain.h\"\n#endif\nint c = 1;\n")
            .with_dir("/q")
            .with_dir("/d1")
            .with_dir("/d2")
            .with_dir("/d3")
            .with_dir("/abs")
            .with_dir("/emb")
    };

    let check_all = |log: &LookupLog, fs: &mut MemoryFs| -> Result<(), String> {
        let specs = [
            SearchDirSpec::new("/q", DirGroup::Quoted),
            SearchDirSpec::new("/d1", DirGroup::Angled),
            SearchDirSpec::new("/d2", DirGroup::Angled),
            SearchDirSpec::new("/d3", DirGroup::Angled),
        ];
        let sl = SearchList::build(&specs, true, fs);
        log.check(&sl, &["/emb".to_owned()], fs, &|_| false, Trust::Nothing)
    };

    // 1. Opt-in OFF records only the live `#include "chain.h"`.
    let (log_off, loaded_off, skipped_off) = run(base_fs(), false);
    assert!(skipped_off.is_empty());
    assert_eq!(log_off.lookups.len(), 1);
    assert_eq!(log_off.lookups[0].name, "chain.h");
    assert_eq!(log_off.lookups[0].form, LookupForm::Include);

    // 2. Opt-in ON with all skipped targets missing records each probe as Missing
    //    with the full search-dir chain in `tried()`, without opening any extra file.
    let (log_miss, loaded_miss, skipped_miss) = run(base_fs(), true);
    assert_eq!(loaded_miss, loaded_off);
    assert!(skipped_miss.is_empty());
    assert_eq!(log_miss.first_difference(&log_miss), None);
    assert_eq!(check_all(&log_miss, &mut base_fs()), Ok(()));

    let chain_next = log_miss
        .lookups
        .iter()
        .find(|l| l.name == "chain.h" && l.form == LookupForm::Next)
        .expect("skipped #include_next logged");
    assert_eq!(chain_next.found, Found::Missing);
    assert_eq!(log_miss.tried(chain_next), ["/d2", "/d3"]);

    let quoted = log_miss
        .lookups
        .iter()
        .find(|l| l.name == "quoted.h" && !l.angled)
        .expect("skipped quoted include logged");
    assert_eq!(quoted.found, Found::Missing);
    assert_eq!(log_miss.tried(quoted), ["/p", "/q", "/d1", "/d2", "/d3"]);

    let angled = log_miss
        .lookups
        .iter()
        .find(|l| l.name == "angled.h" && l.angled)
        .expect("skipped angled include logged");
    assert_eq!(angled.found, Found::Missing);
    // Angled lookup skips `/p` and `-iquote` `/q`.
    assert_eq!(log_miss.tried(angled), ["/d1", "/d2", "/d3"]);

    // 3. Creating an unrelated file in `/d1` or `/q` does NOT change `LookupLog`.
    let (log_unrelated, _, _) = run(
        base_fs().with_file("/d1/unrelated.h", "int u;\n").with_file("/q/angled.h", "int q;\n"),
        true,
    );
    assert_eq!(log_miss, log_unrelated);
    assert_eq!(log_miss.first_difference(&log_unrelated), None);
    assert_eq!(
        check_all(
            &log_miss,
            &mut base_fs()
                .with_file("/d1/unrelated.h", "int u;\n")
                .with_file("/q/angled.h", "int q;\n"),
        ),
        Ok(())
    );

    // 4. Creating skipped targets in `/d3` (quoted, angled, next, absolute, embed)
    //    changes `LookupLog` while keeping every unopened target `Identified` and NOT loaded.
    let populated_fs = || {
        base_fs()
            .with_file("/d3/quoted.h", "#error MUST_NOT_OPEN\n")
            .with_file("/d3/angled.h", "#error MUST_NOT_OPEN\n")
            .with_file("/d3/chain.h", "#error MUST_NOT_OPEN\n")
            .with_file("/abs/only.h", "#error MUST_NOT_OPEN\n")
            .with_file("/emb/res.bin", "BYTES")
    };
    let (log_d3, loaded_d3, skipped_d3) = run(populated_fs(), true);
    assert_eq!(loaded_d3, loaded_off, "unopened skipped targets must not be loaded");
    assert_eq!(skipped_d3.len(), 5);
    for (name, is_loaded, origin) in &skipped_d3 {
        assert!(!is_loaded, "{name} must not be loaded");
        assert_eq!(*origin, FileOrigin::Identified, "{name} must be Identified");
    }
    assert_ne!(log_miss, log_d3);
    assert!(log_miss.first_difference(&log_d3).is_some());
    assert!(check_all(&log_miss, &mut populated_fs()).is_err());
    assert_eq!(check_all(&log_d3, &mut populated_fs()), Ok(()));

    // 5. Higher-precedence dir `/d2` adding `chain.h` shadows `/d3/chain.h` -> changes `LookupLog`.
    let shadowed_fs = || populated_fs().with_file("/d2/chain.h", "#error SHADOW\n");
    let (log_d2, loaded_d2, _) = run(shadowed_fs(), true);
    assert_eq!(loaded_d2, loaded_off);
    assert_ne!(log_d3, log_d2);
    let diff = log_d3.first_difference(&log_d2).expect("shadowing must change LookupLog");
    assert!(diff.contains("chain.h"), "{diff}");
    let err = check_all(&log_d3, &mut shadowed_fs()).expect_err("check must detect shadow");
    assert!(err.contains("/d2/chain.h"), "{err}");

    // 6. Lower-precedence dir `/d3` adding a shadowed target behind `/d2/chain.h`
    //    does NOT change `LookupLog` when `/d2/chain.h` already wins.
    let without_d3_chain = || {
        base_fs()
            .with_file("/d3/quoted.h", "#error MUST_NOT_OPEN\n")
            .with_file("/d3/angled.h", "#error MUST_NOT_OPEN\n")
            .with_file("/d2/chain.h", "#error SHADOW\n")
            .with_file("/abs/only.h", "#error MUST_NOT_OPEN\n")
            .with_file("/emb/res.bin", "BYTES")
    };
    let (log_d2_only, _, _) = run(without_d3_chain(), true);
    assert_eq!(log_d2, log_d2_only);
    assert_eq!(check_all(&log_d2_only, &mut shadowed_fs()), Ok(()));

    // 7. Removing `/abs/only.h` is caught by `check_absolute` as well as `LookupLog` diff.
    let mut no_abs = base_fs()
        .with_file("/d3/quoted.h", "#error MUST_NOT_OPEN\n")
        .with_file("/d3/angled.h", "#error MUST_NOT_OPEN\n")
        .with_file("/d3/chain.h", "#error MUST_NOT_OPEN\n")
        .with_file("/emb/res.bin", "BYTES");
    let abs_err = log_d3.check_absolute(&mut no_abs, &|_| false).expect_err("missing abs");
    assert!(abs_err.contains("/abs/only.h"), "{abs_err}");
}

/// WP-5196: skipped-group probes are tagged `skipped_probe = true` in
/// `LookupLog` (deduplicated with `skipped_probe = true` if also observed by a
/// live lookup in either order), never trust producer misses in `check` or
/// `check_same_list`, and catch appearing, disappearing, and shadowed skipped
/// targets by `stat` only (zero opens), while live-lookup miss trust stays
/// unchanged.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5196_skipped_probes_rechecked_while_live_trust_unchanged() {
    let record_pp = |mut fs: MemoryFs, main: &str, dirs: &[(&str, DirGroup)], embed: &[&str]| {
        let interner = Interner::new();
        let sm = SourceManager::new();
        let l = list(&mut fs, dirs);
        let main_id = fs.open(&sm, main).expect("main file");
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_resolve_skipped = true;
        let embed = embed.iter().map(|&d| d.to_owned()).collect();
        let mut hs = HeaderSearch::new(fs, l).with_embed_dirs(embed);
        hs.record_lookups();
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.set_include_resolver(Box::new(hs));
        pp.enter_main_file(main_id);
        let mut out = String::new();
        print_preprocessed(
            &mut pp,
            PrintOptions { line_markers: false, line_directives: false, ucn_as_utf8: false },
            &mut out,
        );
        assert_eq!(engine.error_count(), 0);
        pp.take_lookup_log().expect("recorded")
    };

    let base_fs = || {
        MemoryFs::new()
            .with_file(
                "/p/pre.h",
                "\
#include <live_hit.h>
#if __has_include(<live_miss.h>)
#endif
#if 0
#include <opt_skipped.h>
#include \"q_skipped.h\"
#include <found_skipped.h>
#include \"only_skipped.h\"
#embed <res_miss.bin>
#embed <res_hit.bin>
#endif
",
            )
            .with_file("/d1/live_hit.h", "int live_v = 1;\n")
            .with_file("/d2/found_skipped.h", "#error MUST_NOT_OPEN\n")
            .with_file("/p/only_skipped.h", "#error MUST_NOT_OPEN\n")
            .with_file("/e2/res_hit.bin", "DATA")
            .with_dir("/d1")
            .with_dir("/d2")
            .with_dir("/extra")
            .with_dir("/e1")
            .with_dir("/e2")
    };
    let same_dirs = &[("/d1", A), ("/d2", A)];
    let other_dirs = &[("/extra", A), ("/d1", A), ("/d2", A)];
    let embeds = ["/e1".to_owned(), "/e2".to_owned()];

    let log = record_pp(base_fs(), "/p/pre.h", same_dirs, &["/e1", "/e2"]);
    assert!(log.has_skipped_probes());
    let flag_of =
        |name: &str| log.lookups.iter().find(|l| l.name == name).expect(name).skipped_probe;
    assert!(!flag_of("live_hit.h"));
    assert!(!flag_of("live_miss.h"));
    assert!(flag_of("opt_skipped.h"));
    assert!(flag_of("q_skipped.h"));
    assert!(flag_of("found_skipped.h"));
    assert!(flag_of("only_skipped.h"));
    assert!(flag_of("res_miss.bin"));
    assert!(flag_of("res_hit.bin"));

    // Only live-opened files are in `known`; unopened skipped targets are NOT.
    let known = |p: &str| p == "/d1/live_hit.h";
    let check_both = |fs: &MemoryFs| -> (Result<(), String>, Result<(), String>) {
        let mut fs1 = fs.clone();
        let l1 = list(&mut fs1, same_dirs);
        let opens1 = fs1.queries().0;
        let r1 = log.check_same_list(&l1, &embeds, &mut fs1, &known);
        assert_eq!(fs1.queries().0, opens1, "check_same_list must not open files");

        let mut fs2 = fs.clone();
        let l2 = list(&mut fs2, other_dirs);
        let opens2 = fs2.queries().0;
        let r2 = log.check(&l2, &embeds, &mut fs2, &known, SAME_CWD);
        assert_eq!(fs2.queries().0, opens2, "check must not open files");
        (r1, r2)
    };

    // Baseline and unrelated file in `/d2`: both pass!
    assert_eq!(check_both(&base_fs()), (Ok(()), Ok(())));
    assert_eq!(check_both(&base_fs().with_file("/d2/unrelated.h", "int u;\n")), (Ok(()), Ok(())));

    // Live `__has_include(<live_miss.h>)` appearing in producer-searched `/d2`:
    // live trust rule is unchanged (both pass under ProducerMisses / same_list).
    assert_eq!(check_both(&base_fs().with_file("/d2/live_miss.h", "int m;\n")), (Ok(()), Ok(())));

    // 1. Skipped miss `<opt_skipped.h>` appearing in producer-searched `/d2`: both refuse!
    let (r1, r2) = check_both(&base_fs().with_file("/d2/opt_skipped.h", "#error X\n"));
    let want =
        Err("lookup of <opt_skipped.h> now finds '/d2/opt_skipped.h' (was not found)".into());
    assert_eq!((r1, r2), (want.clone(), want));

    // 2. Skipped quoted miss `"q_skipped.h"` appearing beside includer `/p`: both refuse!
    let (r1, r2) = check_both(&base_fs().with_file("/p/q_skipped.h", "#error X\n"));
    let want = Err("lookup of \"q_skipped.h\" now finds '/p/q_skipped.h' (was not found)".into());
    assert_eq!((r1, r2), (want.clone(), want));

    // 3. Unopened skipped hit `/d2/found_skipped.h` shadowed by `/d1/found_skipped.h`: both refuse!
    let (r1, r2) = check_both(&base_fs().with_file("/d1/found_skipped.h", "#error SHADOW\n"));
    let want = Err(
        "lookup of <found_skipped.h> now finds '/d1/found_skipped.h' (was '/d2/found_skipped.h')"
            .into(),
    );
    assert_eq!((r1, r2), (want.clone(), want));

    // 4. Unopened skipped hit `/d2/found_skipped.h` deleted: both refuse!
    let no_found = MemoryFs::new()
        .with_file("/p/pre.h", "")
        .with_file("/d1/live_hit.h", "int live_v = 1;\n")
        .with_file("/p/only_skipped.h", "#error MUST_NOT_OPEN\n")
        .with_file("/e2/res_hit.bin", "DATA")
        .with_dir("/d1")
        .with_dir("/d2")
        .with_dir("/extra")
        .with_dir("/e1")
        .with_dir("/e2");
    let (r1, r2) = check_both(&no_found);
    let want =
        Err("lookup of <found_skipped.h> now finds nothing (was '/d2/found_skipped.h')".into());
    assert_eq!((r1, r2), (want.clone(), want));

    // 5. Unopened skipped includer hit `/p/only_skipped.h` deleted: both refuse!
    let no_only = MemoryFs::new()
        .with_file("/p/pre.h", "")
        .with_file("/d1/live_hit.h", "int live_v = 1;\n")
        .with_file("/d2/found_skipped.h", "#error MUST_NOT_OPEN\n")
        .with_file("/e2/res_hit.bin", "DATA")
        .with_dir("/d1")
        .with_dir("/d2")
        .with_dir("/extra")
        .with_dir("/e1")
        .with_dir("/e2");
    let (r1, r2) = check_both(&no_only);
    let want =
        Err("lookup of \"only_skipped.h\" now finds nothing (was '/p/only_skipped.h')".into());
    assert_eq!((r1, r2), (want.clone(), want));

    // 6. Skipped `#embed <res_miss.bin>` appearing in `/e2`, and `#embed <res_hit.bin>` shadowed in `/e1` or removed:
    let (r1, r2) = check_both(&base_fs().with_file("/e2/res_miss.bin", "NEW"));
    let want =
        Err("lookup of #embed <res_miss.bin> now finds '/e2/res_miss.bin' (was not found)".into());
    assert_eq!((r1, r2), (want.clone(), want));

    let (r1, r2) = check_both(&base_fs().with_file("/e1/res_hit.bin", "SHADOW"));
    let want =
        Err("lookup of #embed <res_hit.bin> now finds '/e1/res_hit.bin' (was '/e2/res_hit.bin')"
            .into());
    assert_eq!((r1, r2), (want.clone(), want));

    let no_emb_hit = MemoryFs::new()
        .with_file("/p/pre.h", "")
        .with_file("/d1/live_hit.h", "int live_v = 1;\n")
        .with_file("/d2/found_skipped.h", "#error MUST_NOT_OPEN\n")
        .with_file("/p/only_skipped.h", "#error MUST_NOT_OPEN\n")
        .with_dir("/d1")
        .with_dir("/d2")
        .with_dir("/extra")
        .with_dir("/e1")
        .with_dir("/e2");
    let (r1, r2) = check_both(&no_emb_hit);
    let want =
        Err("lookup of #embed <res_hit.bin> now finds nothing (was '/e2/res_hit.bin')".into());
    assert_eq!((r1, r2), (want.clone(), want));

    // 7. Deduplication when both live and skipped probe observe the same lookup (in either order):
    //    one entry, with `skipped_probe = true`.
    let live_then_skipped = record_pp(
        MemoryFs::new()
            .with_file(
                "/p/a.h",
                "#if __has_include(<both.h>)\n#endif\n#if 0\n#include <both.h>\n#endif\n",
            )
            .with_dir("/d1")
            .with_dir("/d2"),
        "/p/a.h",
        same_dirs,
        &[],
    );
    let skipped_then_live = record_pp(
        MemoryFs::new()
            .with_file(
                "/p/b.h",
                "#if 0\n#include <both.h>\n#endif\n#if __has_include(<both.h>)\n#endif\n",
            )
            .with_dir("/d1")
            .with_dir("/d2"),
        "/p/b.h",
        same_dirs,
        &[],
    );
    for merged in [&live_then_skipped, &skipped_then_live] {
        let both: Vec<_> = merged.lookups.iter().filter(|l| l.name == "both.h").collect();
        assert_eq!(both.len(), 1, "must deduplicate live + skipped to one entry");
        assert!(both[0].skipped_probe, "merged lookup must keep skipped_probe = true");
    }
}
