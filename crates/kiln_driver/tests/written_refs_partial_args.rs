//! WP-5613: the written-reference table of names inside a partial
//! specialization's argument list ([temp.spec.partial.general];
//! spec/ast.md §18.4, §18.9.4, §18.14.6), where the argument is a closure
//! call, an `offsetof` or a reflect-expression, and the same loss of a key in
//! a function template's signature.
//!
//! Every program is read as text, through a PCH snapshot and through a
//! module file, at compatibility levels 22 and 19, with keys off and on.
//! Its table must be the same each time (a snapshot carries no discarded-only
//! marks, spec/ast.md §18.14.14), and must be the pinned one.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

/// Dumps print sizes and declaration positions: one target for every host.
const TARGET: &str = "--target=aarch64-unknown-linux-gnu";
const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];
const KEYS: &str = "-fkiln-written-ref-keys";
const REFS: &str = "-fkiln-written-refs";
const DUMP: &str = "-fkiln-dump-written-refs";

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn run(dir: &Path, args: &[&str]) -> (String, String) {
    let o = Command::new(kilnpp())
        .arg(TARGET)
        .args(args)
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "{args:?}: {:?}\n{stderr}", o.status);
    assert!(!stderr.contains("internal check failed"), "{args:?}:\n{stderr}");
    (String::from_utf8_lossy(&o.stdout).into_owned(), stderr)
}

/// `dump` without its discarded-only marks.
fn unmarked(dump: &str) -> String {
    dump.split_inclusive('\n').filter(|l| !l.contains(" discarded-only=")).collect()
}

/// The dump of a use of the declarations `hdr`, which are read as text,
/// from a PCH snapshot and from a module file: the same each time, except
/// for the discarded-only marks: a snapshot does not carry them (§18.14.14),
/// so a unit that restores one prints only those of its own calls.
fn dump_each_way(name: &str, std: &[&str], level: &str, keys: bool, hdr: &str) -> String {
    dump_split(name, std, level, keys, hdr, "int main() { return use(); }\n")
}

/// As [`dump_each_way`], with `main` after the declarations `hdr`. The
/// declarations have C++ language linkage in the module, so that `main` can
/// define a class they declare ([module.unit]/7).
fn dump_split(name: &str, std: &[&str], level: &str, keys: bool, hdr: &str, main: &str) -> String {
    let dir = scratch(&format!("{name}-{}-{keys}", &level[15..]));
    std::fs::write(dir.join("hdr.h"), hdr).unwrap();
    std::fs::write(dir.join("text.cpp"), format!("#include \"hdr.h\"\n{main}")).unwrap();
    std::fs::write(dir.join("pch.cpp"), format!("// the PCH\n{main}")).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{main}")).unwrap();
    std::fs::write(
        dir.join("m.cppm"),
        "module;\nexport module m;\nexport extern \"C++\" {\n#include \"hdr.h\"\n}\n",
    )
    .unwrap();

    let mut on = std.to_vec();
    on.extend([level, REFS]);
    if keys {
        on.push(KEYS);
    }
    let with = |more: &[&str]| run(&dir, &[on.as_slice(), more].concat());

    let (text, _) = with(&["-fsyntax-only", DUMP, "text.cpp"]);
    let _ = with(&["-x", "c++-header", "hdr.h", "-o", "hdr.pch"]);
    let (pch, log) = with(&["-fsyntax-only", DUMP, "-v", "-include-pch", "hdr.pch", "pch.cpp"]);
    assert!(log.contains("snapshot matches; restoring it"), "{name} {level}:\n{log}");
    assert_eq!(
        unmarked(&pch),
        unmarked(&text),
        "{name} {level} keys={keys}: the PCH's table is not the text's"
    );
    let _ = with(&["--precompile", "m.cppm", "-o", "m.pcm"]);
    let (import, _) = with(&["-fsyntax-only", DUMP, "-fmodule-file=m=m.pcm", "import.cpp"]);
    assert_eq!(import, text, "{name} {level} keys={keys}: the module's table is not the text's");
    text
}

fn lines<'a>(dump: &'a str, has: &str) -> Vec<&'a str> {
    dump.lines().filter(|l| l.contains(has)).collect()
}

/// A closure in the argument list belongs to the partial, so the scope of
/// its parameters leads back to the list a key's name is printing.
#[test]
fn closure_in_a_partial_argument_names_the_arguments_once() {
    let hdr = "\
template <class T> T dv();
struct S { int size; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())))> {
  static constexpr int v = 1;
};
inline int use() { return P<S>::v * 2 + P<int>::v; }
";
    let rows = [
        "keys  key=deduce:P@hdr.h:4:27<type-parameter-0-0, decltype((void)(P@hdr.h:4:27<(enclosing arguments)>::(lambda #1)(dv<type-parameter-0-0 *>())))>::(lambda #3)::operator()(type-parameter-0-0 *) const -> decltype(function-parameter-0-0:type-parameter-0-0 *->size) template<type-parameter-0-0><int>#signature/e0 rows=1 unaccounted=0 failed cert=1",
        "keys  key=partial:P@hdr.h:4:27<S, void> rows=3 unaccounted=0 cert=1",
    ];
    for level in LEVELS {
        let _ = dump_each_way("wp5613-closure", &["-std=c++20"], level, false, hdr);
        let dump = dump_each_way("wp5613-closure", &["-std=c++20"], level, true, hdr);
        assert_eq!(lines(&dump, " rows="), rows, "{level}:\n{dump}");
    }
}

/// The parse records the member name; the check that the partial is more
/// specialized than the primary substitutes the argument and records none.
#[test]
fn offsetof_in_a_partial_argument_is_recorded_once() {
    let hdr = "\
struct In { int c; int d[4]; };
struct S { int a; In b[3]; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)__builtin_offsetof(T, a))> { static constexpr int v = 1; };
template <class T, class = void> constexpr int V = 0;
template <class T> constexpr int V<T, decltype((void)__builtin_offsetof(S, b[sizeof(T)].d[1]))> = 1;
inline int use() { return P<S>::v + P<int>::v + V<char>; }
";
    let rows = [
        "hdr.h:4:69-4:70  designator  'a' -> (dependent) in=P@hdr.h:4:27",
        "hdr.h:6:76-6:77  designator  'b' -> S::b@hdr.h:2:22 in=V@hdr.h:6:34",
        "hdr.h:6:89-6:90  designator  'd' -> In::d@hdr.h:1:24 in=V@hdr.h:6:34",
    ];
    for level in LEVELS {
        for keys in [false, true] {
            let dump = dump_each_way("wp5613-offsetof", &["-std=c++20"], level, keys, hdr);
            assert_eq!(lines(&dump, "  designator  '"), rows, "{level} keys={keys}:\n{dump}");
        }
    }
}

/// The operand's name has a row in the key of the match it rejects and in
/// that of the match it lets through (WP-5560): both keys are complete.
#[test]
fn reflected_name_in_a_partial_argument_has_a_row_in_each_key() {
    let hdr = "\
struct S { int size; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)^^T::size)> { static constexpr int v = 1; };
inline int use() { return P<S>::v + P<int>::v; }
";
    for level in LEVELS {
        for keys in [false, true] {
            let std = ["-std=c++26", "-freflection"];
            let dump = dump_each_way("wp5613-reflect", &std, level, keys, hdr);
            let misses: &[&str] = if keys {
                &[]
            } else {
                &["spec-miss  hdr.h:3:52 spec=P@hdr.h:3:27 frame=discarded-no-key"]
            };
            assert_eq!(lines(&dump, "spec-miss"), misses, "{level} keys={keys}:\n{dump}");
            if keys {
                let rows = [
                    "keys  key=partial:P@hdr.h:3:27<S, void> rows=1 unaccounted=0 cert=1",
                    "keys  key=partial:P@hdr.h:3:27<int, void> rows=1 unaccounted=0 failed cert=1",
                ];
                assert_eq!(lines(&dump, " rows="), rows, "{level}:\n{dump}");
            }
        }
    }
}

/// The `spec-miss` lines and the key summaries of `hdr`, with keys off and
/// on, each way a table can be read.
fn assert_misses(name: &str, hdr: &str, off: &[&str], on: &[&str], keys: &[&str]) {
    let std = ["-std=c++26", "-freflection"];
    for level in LEVELS {
        let dump = dump_each_way(name, &std, level, false, hdr);
        assert_eq!(lines(&dump, "spec-miss"), off, "{name} {level} keys off:\n{dump}");
        let dump = dump_each_way(name, &std, level, true, hdr);
        assert_eq!(lines(&dump, "spec-miss"), on, "{name} {level} keys on:\n{dump}");
        // Level 19 checks the constraints after the signature.
        let step = if level == LEVELS[0] { "#deduce/" } else { "#post/" };
        let keys: Vec<_> = keys.iter().map(|k| k.replace("#CONSTRAINT/", step)).collect();
        assert_eq!(lines(&dump, " rows="), keys, "{name} {level} keys on:\n{dump}");
    }
}

/// The key's header would print `...` for the name that fails. The failed attempt commits no key and says so by its line in both
/// modes (spec/ast.md §18.9.4 "Misses", §18.14.3).
#[test]
fn a_failed_reflected_name_is_a_miss_with_keys_on_and_off() {
    let signature = "\
template <class T> constexpr int f(decltype((void)^^T::size) *) { return 1; }
template <class... Ts> constexpr int f(...) { return 0; }
inline int use() { return f<int>((int *)nullptr); }
";
    assert_misses(
        "wp5613-miss-signature",
        signature,
        &["spec-miss  hdr.h:1:56 spec=f@hdr.h:1:34 frame=discarded-no-key"],
        &["spec-miss  hdr.h:1:56 spec=f@hdr.h:1:34 frame=discarded-no-key"],
        &[],
    );
    let requirement = "\
template <class T> constexpr int f(int (*)[requires { ^^T::size; } ? 1 : -1]) { return 1; }
template <class T> constexpr int f(...) { return 0; }
inline int use() { return f<int>(nullptr); }
";
    assert_misses(
        "wp5613-miss-requirement",
        requirement,
        &["spec-miss  hdr.h:1:60 spec=f@hdr.h:1:34 frame=discarded-no-key"],
        &["spec-miss  hdr.h:1:60 spec=f@hdr.h:1:34 frame=discarded-no-key"],
        &[],
    );
    // An attempt that makes a closure commits no key (WP-5696).
    let closure = "\
template <class T> T dv();
template <class T> using al = decltype((void)([](auto *p) -> decltype(^^T::size) { return ^^T::size; }(dv<T *>())));
template <class T> constexpr int f(al<T> *) { return 1; }
template <class... Ts> constexpr int f(...) { return 0; }
inline int use() { return f<int>((int *)nullptr); }
";
    let line = ["spec-miss  hdr.h:2:76 spec=f@hdr.h:3:34 frame=discarded-no-key"];
    assert_misses("wp5613-miss-closure", closure, &line, &line, &[]);
}

/// A name that fails in a requirement leaves the substitution going, and the
/// associated constraints reject the deduction. Where the header prints all of
/// the template, the key counts the name that has no entry.
#[test]
fn a_deduction_its_constraints_reject_counts_the_failed_name() {
    let hdr = "\
template <class T> constexpr int f(int (*)[requires { ^^T::nope; } ? 1 : 1]) requires (sizeof(T) == 99) { return 1; }
template <class T> constexpr int f(...) { return 0; }
inline int use() { return f<int>(nullptr); }
";
    let line = ["spec-miss  hdr.h:1:60 spec=f@hdr.h:1:34 frame=discarded-no-key"];
    assert_misses("wp5613-miss-rejected", hdr, &line, &line, &[]);
    let hdr = "\
template <class T> T dv();
template <class T, int = sizeof(int[requires { dv<T *>()->T::nope::~nope(); } ? 1 : 1])>
constexpr int f(int) requires (sizeof(T) == 99) { return 1; }
template <class T> constexpr int f(...) { return 0; }
inline int use() { return f<int>(0); }
";
    for level in LEVELS {
        let dump = dump_each_way("wp5613-rejected", &["-std=c++20"], level, true, hdr);
        let keys = lines(&dump, " rows=");
        assert_eq!(keys.len(), 1, "{level}:\n{dump}");
        assert!(keys[0].starts_with("keys  key=deduce:f(int) -> int "), "{level}: {}", keys[0]);
        assert!(
            // The name, and the `->` and the last `nope` no row shows (WP-5745).
            keys[0].ends_with("/e1 rows=2 unaccounted=3 failed cert=0"),
            "{level}: {}",
            keys[0]
        );
    }
}

/// A requirement around the name: with keys off only the rejected match has a
/// miss, at the name. With keys on each key has a row for the name, and one
/// miss for the value of the requires-expression.
#[test]
fn a_match_past_a_requirement_with_a_reflected_name_has_a_row() {
    let hdr = "\
struct S { int size; };
template <class T, class = void> struct R { static constexpr int v = 0; };
template <class T> struct R<T, decltype((void)sizeof(int[requires { ^^T::size; } ? 1 : -1]))> { static constexpr int v = 1; };
inline int use() { return R<S>::v + R<int>::v; }
";
    assert_misses(
        "wp5613-miss-match",
        hdr,
        &["spec-miss  hdr.h:3:74 spec=R@hdr.h:3:27 frame=discarded-no-key"],
        &[],
        &[
            "keys  key=partial:R@hdr.h:3:27<S, void> rows=1 unaccounted=1 cert=0",
            // With one written `T`, which no row shows (WP-5745).
            "keys  key=partial:R@hdr.h:3:27<int, void> rows=1 unaccounted=2 failed cert=0",
        ],
    );
}

/// A pseudo-destructor's type-name that fails in a requirement has no entry
/// to give the failure. No key encloses the calls in `use`, so the failed
/// deduction's own key counts the miss.
#[test]
fn failed_name_in_a_signature_leaves_an_incomplete_key() {
    let hdr = "\
template <class T> T dv();
struct S { using type = S; };
template <class T> constexpr auto f(int) -> decltype(sizeof(int[requires { typename T::type; dv<T *>()->T::nope::~nope(); } ? 1 : -1])) { return 1; }
template <class T> constexpr int f(...) { return 0; }
inline int use() { return f<S>(0) + f<S>(0); }
";
    for level in LEVELS {
        let _ = dump_each_way("wp5613-deduce", &["-std=c++20"], level, false, hdr);
        let dump = dump_each_way("wp5613-deduce", &["-std=c++20"], level, true, hdr);
        let keys = lines(&dump, " rows=");
        assert_eq!(keys.len(), 1, "{level}:\n{dump}");
        assert!(keys[0].starts_with("keys  key=deduce:f(int) -> "), "{level}:\n{dump}");
        assert!(
            // The name, and the `->` and the last `nope` no row shows (WP-5745).
            keys[0].ends_with("#signature/e1 rows=3 unaccounted=3 failed cert=0"),
            "{level}:\n{dump}"
        );
    }
}

/// The three ways a call of a function template can fail inside a closure of
/// its signature: a name no row can hold, a reflected name, a member name.
/// The name, the language arguments, the return type and the key's account.
///
/// The first two have none: the header of a key would name the closure by its
/// number only (§18.14.3).
const FAILED_CALLS: [(&str, &[&str], &str, &str); 3] = [
    (
        "lost",
        &["-std=c++20"],
        "decltype([]<class U>(U) -> decltype(sizeof(int[requires { dv<U *>()->U::nope::~nope(); } ? 1 : -1])) { return 0; }(t))",
        "",
    ),
    (
        "reflect",
        &["-std=c++26", "-freflection"],
        "decltype([]<class U>(U) -> decltype((void)^^U::nope, 0) { return 0; }(t))",
        "",
    ),
    (
        "member",
        &["-std=c++20"],
        "decltype([](auto *p) -> decltype(p->nope) { return 0; }(&t))",
        "rows=1 unaccounted=0 failed cert=1",
    ),
];

/// The lines of `dump` that describe a key, without those that name a use of
/// it (its places and its discarded-only marks).
///
/// The key of `f` itself is left out: whether it exists depends on the number
/// of calls (WP-5696, pinned by [`the_key_of_an_attempt_that_makes_a_closure`]).
fn key_lines(dump: &str) -> Vec<&str> {
    let mut k: Vec<_> = dump
        .lines()
        .filter(|l| l.starts_with("keys  key=") && !l.starts_with("keys  key=deduce:f("))
        .filter(|l| !l.contains(" place=") && !l.contains(" discarded-only="))
        .collect();
    k.sort_unstable();
    k
}

/// `one`, the key lines of a unit that calls once, as the unit has them that
/// calls again: a repeat has closures of its own under the first attempt's
/// names, so each complete key is `diverged` and certifies nothing (WP-6333,
/// spec/ast.md §18.14.12).
fn repeated(one: &[&str]) -> Vec<String> {
    let (single, twice) = ("unaccounted=0 failed cert=1", "unaccounted=1 diverged failed cert=0");
    one.iter().map(|l| l.replace(single, twice)).collect()
}

/// A failed call substitutes the signature again each time, with a closure
/// of its own, and the attempts share one key (spec/ast.md §18.14.1): that of
/// a unit which calls once, wherever the calls are. A repeat takes its
/// certificate away ([`repeated`]).
#[test]
fn equal_failed_calls_share_one_key() {
    for (name, std, ret, account) in FAILED_CALLS {
        let hdr = |uses: &str| {
            format!(
                "template <class T> T dv();\nstruct S {{ using type = S; }};\n\
                 template <class T> constexpr auto f(T t) -> {ret} {{ return 1; }}\n\
                 constexpr int f(...) {{ return 0; }}\n\
                 {uses}\n"
            )
        };
        let (single, more) = ("inline int use() { return f(S{}); }", "f(S{}) + f(S{}) + use()");
        let thrice = "inline int use() { return f(S{}) + f(S{}) + f(S{}); }";
        for level in LEVELS {
            let test = format!("wp5613-share-{name}");
            let one = dump_each_way(&format!("{test}-1"), std, level, true, &hdr(single));
            let one = key_lines(&one);
            let rows: Vec<_> = one.iter().filter(|l| l.contains(" rows=")).collect();
            assert_eq!(rows.len(), usize::from(!account.is_empty()), "{name} {level}:\n{one:#?}");
            for row in rows {
                assert!(row.ends_with(&format!("#signature/e0 {account}")), "{level}: {row}");
                assert!(row.starts_with("keys  key=deduce:f<S>("), "{level}: {row}");
            }
            // All in one expression, then one there and two after it. In one
            // expression kiln reuses the failed attempt (WP-6614), so there
            // is no repeat. Clang substitutes again: once kiln does too,
            // these keys are `diverged` as well, and the first comparison
            // expects `repeated(&one)`.
            let three = dump_each_way(&format!("{test}-3"), std, level, true, &hdr(thrice));
            assert_eq!(key_lines(&three), one, "{name} {level}, three calls");
            let main = format!("int main() {{ return {more}; }}\n");
            let split = dump_split(&format!("{test}-s"), std, level, true, &hdr(single), &main);
            assert_eq!(key_lines(&split), repeated(&one), "{name} {level}, calls on both sides");
        }
    }
}

/// The closure in the head of a lambda is read before the lambda's template
/// exists when the unit's own call makes it, and after that when it comes from
/// a PCH: the calls on both sides still share one key.
#[test]
fn a_closure_in_a_lambdas_head_is_found_after_a_restore() {
    let hdr = |calls: &str| {
        format!(
            "struct S {{ int size; }};\n\
             template <class T> auto f(T t) -> decltype([]<class U, class V = \
             decltype([](U *) {{ return 0; }})>(U u) -> decltype(u.nope) {{}}(t));\n\
             constexpr int f(...) {{ return 0; }}\n\
             inline int use() {{ return {calls}; }}\n"
        )
    };
    let (single, main) = (hdr("f(S{})"), "int main() { return f(S{}) + use(); }\n");
    for level in LEVELS {
        let std = &["-std=c++20"];
        let one = dump_each_way("wp5613-head-1", std, level, true, &single);
        assert!(!key_lines(&one).is_empty(), "{level}:\n{one}");
        let split = dump_split("wp5613-head-s", std, level, true, &single, main);
        assert_eq!(key_lines(&split), repeated(&key_lines(&one)), "{level}, calls on both sides");
    }
}

/// The signature of `in` is formed while that of `out` is, between its two
/// closures: each closure belongs to its own signature's attempt, also when
/// the calls are repeated.
#[test]
fn a_signature_formed_inside_another_keeps_its_closures() {
    let hdr = |calls: &str| {
        format!(
            "struct S {{}};\nstruct G {{ int size; }};\n\
             template <class T> constexpr auto in(T *t)\n\
             \x20   -> decltype([](auto *p) -> decltype(p->size) {{ return 0; }}(t)) {{ return 1; }}\n\
             constexpr char in(...) {{ return 0; }}\n\
             template <class T> constexpr auto out(T *t)\n\
             \x20   -> decltype([](auto *p) {{ return 0; }}(t), in(t),\n\
             \x20               [](auto *p) -> decltype(p->nope) {{ return 0; }}(t)) {{ return 1; }}\n\
             constexpr int out(...) {{ return 0; }}\n\
             inline int use() {{ return {calls}; }}\n"
        )
    };
    let single = "out((S *)nullptr) + out((G *)nullptr)";
    for level in LEVELS {
        let one = dump_each_way("wp5613-inside-1", &["-std=c++20"], level, true, &hdr(single));
        let rows = lines(&one, " rows=");
        let heads: Vec<_> = rows.iter().filter_map(|l| l.split('(').next()).collect();
        assert_eq!(
            heads,
            ["keys  key=deduce:in<S>", "keys  key=deduce:out<G>", "keys  key=deduce:out<S>"],
            "{level}:\n{one}"
        );
        for row in rows {
            assert!(row.ends_with("#signature/e0 rows=1 unaccounted=0 failed cert=1"), "{row}");
        }
        let twice = hdr(&format!("{single} + {single} + in((S *)nullptr)"));
        let twice = dump_each_way("wp5613-inside-2", &["-std=c++20"], level, true, &twice);
        assert_eq!(key_lines(&twice), repeated(&key_lines(&one)), "{level}");
    }
}

/// Pins a known gap (WP-5696): the failed attempt of `f` that makes the
/// closure commits no key for `f`, and a repeat, which makes none, commits one
/// if the first counted a miss. With the gap closed every line here has the
/// same answer for one, two and three calls.
#[test]
fn the_key_of_an_attempt_that_makes_a_closure() {
    // The name counts one; the rest is the text without a row (WP-5745): all
    // of the operand, or its `->` and last `nope`.
    const THIN: Option<&str> =
        Some("#signature/e0 rows=0 unaccounted=6 failed parameter-only=1 cert=0");
    const FULL: Option<&str> =
        Some("#signature/e0 rows=2 unaccounted=3 failed parameter-only=1 cert=0");
    // A name without a row, and the same without a closure.
    let lost = "sizeof(int[requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1])";
    let cases = [
        ("lost", format!("[](auto) -> decltype({lost}) {{ return 0; }}(t)"), [None, THIN, THIN]),
        ("member", "[](auto x) -> decltype(x.nope) { return 0; }(t)".into(), [None, None, None]),
        ("twin", lost.into(), [FULL, FULL, FULL]),
    ];
    for (name, ret, accounts) in cases {
        for (calls, account) in
            ["f(S{})", "f(S{}) + f(S{})", "f(S{}) + f(S{}) + f(S{})"].into_iter().zip(accounts)
        {
            let hdr = format!(
                "template <class T> T dv();\nstruct S {{ using type = S; }};\n\
                 template <class T> constexpr auto f(T t) -> decltype({ret}) {{ return 1; }}\n\
                 constexpr int f(...) {{ return 0; }}\n\
                 inline int use() {{ return {calls}; }}\n"
            );
            for level in LEVELS {
                let test = format!("wp5613-made-{name}");
                let dump = dump_each_way(&test, &["-std=c++20"], level, true, &hdr);
                let rows = lines(&dump, " rows=");
                let keys: Vec<_> =
                    rows.iter().filter(|l| l.starts_with("keys  key=deduce:f(")).collect();
                assert_eq!(keys.len(), account.iter().len(), "{name} {level} {calls}:\n{dump}");
                for (key, account) in keys.iter().zip(account) {
                    assert!(key.ends_with(account), "{name} {level} {calls}: {key}");
                }
            }
        }
    }
}

/// Other arguments are another attempt, and the closures of one signature
/// keep their places in it in every attempt. The calls with `S` are repeated,
/// so their keys certify nothing ([`repeated`]).
#[test]
fn failed_calls_with_other_arguments_have_other_keys() {
    let hdr = "\
struct S { int one; };
struct Q { int one; };
template <class T> constexpr auto f(T t) -> decltype([](auto *p) -> decltype(p->one) { return 0; }(&t), [](auto *p) -> decltype(p->two) { return 0; }(&t)) { return 1; }
template <class T> constexpr auto g(T t) -> decltype([](auto *p) -> decltype(p->two) { return 0; }(&t), 0) { return 1; }
constexpr int f(...) { return 0; }
constexpr int g(...) { return 0; }
inline int use() { return f(S{}) + f(Q{}) + f(S{}) + g(S{}) + g(Q{}) + g(S{}); }
";
    for level in LEVELS {
        let dump = dump_each_way("wp5613-args", &["-std=c++20"], level, true, hdr);
        let mut heads: Vec<_> = lines(&dump, " rows=")
            .into_iter()
            .map(|l| {
                let (key, account) = l.split_once("#signature/e0 ").expect("a signature key");
                let owner = key["keys  key=deduce:".len()..].split('(').next().unwrap();
                let want = if owner.ends_with("<S>") {
                    "rows=1 unaccounted=1 diverged failed cert=0"
                } else {
                    "rows=1 unaccounted=0 failed cert=1"
                };
                assert_eq!(account, want, "{level}: {l}");
                let (_, op) = key.split_once("::operator()").expect("a call operator");
                let ordinal = &key[key.len() - op.len() - "(lambda #1)::operator()".len()..];
                format!("{owner} {}", &ordinal[.."(lambda #1)".len()])
            })
            .collect();
        heads.sort_unstable();
        let want = ["f<Q> (lambda #2)", "f<S> (lambda #2)", "g<Q> (lambda #1)", "g<S> (lambda #1)"];
        assert_eq!(heads, want, "{level}:\n{dump}");
    }
}

/// An alias, a default template argument and a parameter type that complete
/// past a name no row can hold must have a key: it counts the miss.
#[test]
fn completed_substitution_past_an_unrowed_name_counts_a_miss() {
    let lost = "decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]))";
    let hdr = format!(
        "\
template <class T> T dv();
struct S {{}};
template <class T> using al = {lost};
template <class T, class U = {lost}> struct D {{ static constexpr int v = 1; }};
template <class T, {lost} N> struct N1 {{ static constexpr int v = 1; }};
template <class T, class = void> struct P {{ static constexpr int v = 0; }};
template <class T> struct P<T, decltype((void)al<T>())> {{ static constexpr int v = 1; }};
inline int use() {{ return (int)al<S>() + D<S>::v + N1<S, 1>::v + P<S>::v; }}
"
    );
    for level in LEVELS {
        let _ = dump_each_way("wp5613-complete", &["-std=c++20"], level, false, &hdr);
        let dump = dump_each_way("wp5613-complete", &["-std=c++20"], level, true, &hdr);
        for kind in ["alias:al", "default:", "nttp-type:"] {
            let keys = lines(&dump, " rows=");
            let key: Vec<_> =
                keys.iter().filter(|l| l["keys  key=".len()..].starts_with(kind)).collect();
            assert_eq!(key.len(), 1, "{level} {kind}:\n{dump}");
            // The rejected `nope` and `->`, which have no row, and the miss.
            assert!(key[0].ends_with("rows=2 unaccounted=3 cert=0"), "{level}: {}", key[0]);
            let id = &key[0][..key[0].len() - "rows=2 unaccounted=3 cert=0".len()];
            assert!(dump.contains(&format!("{id}unaccounted-misses=1\n")), "{level}:\n{dump}");
        }
    }
}

/// The shared key keeps the first attempt's content. A later attempt with
/// another outcome or failure marks it `diverged` (spec/ast.md §18.14.12) and
/// an equal one does not: that is `h`, which has no closure. The key of `f` is
/// over the attempt's closure, so every repeat marks it. `h` also counts the
/// written names behind its failure (§18.14.15). The first attempt can
/// be in the snapshot or the module file and the second after it.
#[test]
fn a_shared_key_is_diverged_by_a_different_or_renamed_attempt() {
    const EQUAL: &str = "rows=1 unaccounted=0 failed cert=1";
    const DIVERGED: &str = "rows=1 unaccounted=1 diverged failed cert=0";
    // The accounts of `h` with written names behind its failure: before and
    // after the second attempt.
    const BEHIND: [&str; 2] =
        ["rows=1 unaccounted=2 failed cert=0", "rows=1 unaccounted=3 diverged failed cert=0"];
    // The first of them is in the operand that failed.
    const BEHIND_CALL: [&str; 2] = [
        "rows=1 unaccounted=1 failed behind-failure=1 cert=0",
        "rows=1 unaccounted=2 diverged failed behind-failure=1 cert=0",
    ];
    let cases = [
        // The class is completed in between: fails, then succeeds.
        ("pass", "", "p->nope", "struct S { int nope; };", DIVERGED),
        // Fails, then fails on another name.
        ("other", "", "p->yes, p->nope", "struct S { int yes; };", DIVERGED),
        // Fails twice on the same name.
        ("equal", "", "p->nope", "struct Other { int nope; };", EQUAL),
        // Argument-dependent lookup finds a function only the second time.
        ("adl", "", "adl(p)", "constexpr int adl(S *) { return 1; }", DIVERGED),
        ("adl-other", "", "adl(p), p->nope", "constexpr int adl(S *) { return 1; }", DIVERGED),
        ("adl-not-viable", "", "adl(p)", "constexpr int adl(int, S *) { return 1; }", DIVERGED),
        ("adl-equal", "", "adl(p)", "constexpr int lda(S *) { return 1; }", EQUAL),
        // It finds one that cannot be called both times; then a second one too.
        (
            "adl-second",
            "constexpr int adl(S *, int) { return 1; }",
            "adl(p)",
            "constexpr int adl(S *, int, int) { return 1; }",
            EQUAL,
        ),
        (
            "adl-fits",
            "constexpr int adl(S *, int) { return 1; }",
            "adl(p)",
            "constexpr int adl(S *) { return 1; }",
            DIVERGED,
        ),
    ];
    for (name, before, body, between, account) in cases {
        let hdr = format!(
            "\
namespace N {{ struct S; {before} }}
extern N::S *s;
template <class T> constexpr auto f(T *t) -> decltype([](auto *p) -> decltype({body}) {{ return 1; }}(t)) {{ return 1; }}
constexpr int f(...) {{ return 0; }}
template <class T> constexpr auto h(T *p) -> decltype({body}) {{ return 1; }}
constexpr int h(...) {{ return 0; }}
inline int early() {{ return f(s) + h(s); }}
"
        );
        let between = format!("namespace N {{ {between} }}");
        let late = "inline int late() { return f(s) + h(s); }";
        let main = "int main() { return early() + late(); }\n";
        let [h_one, h_account] = match name {
            "other" => BEHIND,
            "adl-other" => BEHIND_CALL,
            _ => [EQUAL, account],
        };
        for level in LEVELS {
            let test = format!("wp5613-diverged-{name}");
            let check = |dump: &str, accounts: [&str; 2]| {
                let rows = lines(dump, " rows=");
                assert_eq!(rows.len(), 2, "{name} {level}:\n{dump}");
                let keys = ["deduce:f<N::S>(", "deduce:h("];
                for ((row, key), account) in rows.iter().zip(keys).zip(accounts) {
                    assert!(row["keys  key=".len()..].starts_with(key), "{name} {level}: {row}");
                    assert!(
                        row.ends_with(&format!("#signature/e0 {account}")),
                        "{name} {level}: {row}"
                    );
                }
            };
            let run = |part: &str, hdr: &str, main: &str| {
                dump_split(&format!("{test}-{part}"), &["-std=c++20"], level, true, hdr, main)
            };
            let one = "int main() { return early(); }\n";
            check(&run("one", &hdr, one), [EQUAL, h_one]);
            check(&run("in", &format!("{hdr}{between}\n{late}\n"), main), [DIVERGED, h_account]);
            check(
                &run("split", &hdr, &format!("{between}\n{late}\n{main}")),
                [DIVERGED, h_account],
            );
        }
    }
}

/// A closure call as the type of a template's own parameter, and as a value
/// in a partial specialization's arguments: with either switch alone and with
/// both, in every kind of template, for a generic, a constrained and an
/// ordinary lambda.
///
/// Clang rejects the two partial specializations (a type-dependent value in
/// their arguments) and kiln accepts them: if it comes to reject them too,
/// they go from this program.
#[test]
fn a_closure_call_in_a_template_head_has_a_finite_name() {
    let lambdas = [
        ("plain", "[](T *) { return 1; }((T *)nullptr)"),
        ("generic", "[](auto *p) { return 1; }((T *)nullptr)"),
        ("member", "[](auto *p) -> decltype(p->size) { return 1; }((T *)nullptr)"),
        ("constrained", "[](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)"),
        ("head", "[]<C X>(X p) requires C<X> { return 1; }((T *)nullptr)"),
    ];
    for (name, e) in lambdas {
        let hdr = format!(
            "\
struct S {{ int size; }};
struct No {{}};
template <class P> concept C = requires(P p) {{ p->size; }};
template <class T, decltype({e}) V = 1> constexpr int f(int) {{ return V; }}
template <class T> constexpr int f(...) {{ return 0; }}
template <class T, decltype({e}) V = 1> struct A {{ static constexpr int v = V; }};
template <class T, decltype({e}) V = 1> constexpr int var = V;
template <class T, int = 1> struct M {{ static constexpr int v = 0; }};
template <class T> struct M<T, {e}> {{ static constexpr int v = 1; }};
template <class T, int = 1> constexpr int part = 0;
template <class T> constexpr int part<T, {e}> = 1;
inline int use() {{ return f<S>(0) + f<S>(0) + f<No>(0) + A<S>::v + var<S> + M<S>::v + part<S>; }}
"
        );
        for level in LEVELS {
            let test = format!("wp5613-head-{name}");
            let _ = dump_each_way(&test, &["-std=c++20"], level, false, &hdr);
            let dump = dump_each_way(&test, &["-std=c++20"], level, true, &hdr);
            assert!(!key_lines(&dump).is_empty(), "{name} {level}");
            let dir = scratch(&format!("{test}-{}-alone", &level[15..]));
            std::fs::write(dir.join("a.cpp"), &hdr).unwrap();
            let _ = run(&dir, &["-std=c++20", level, KEYS, "-fsyntax-only", "a.cpp"]);
        }
    }
}

/// The key of a requires-clause is named by the closure it constrains. That
/// closure is written in the type of the parameter `I`, so its scope is `I`,
/// whose name prints the type again (WP-5797).
#[test]
fn a_constrained_closure_in_a_parameters_type_has_a_finite_name() {
    let hdr = "\
struct S { static constexpr bool v = true; };
template <class T, decltype([](T *p) requires (T::v) { return 1; }((T *)nullptr)) I = 1> int d(T *) { return I; }
inline int use() { return d((S *)nullptr); }
";
    for level in LEVELS {
        let _ = dump_each_way("wp5797-head", &["-std=c++20"], level, false, hdr);
        let dump = dump_each_way("wp5797-head", &["-std=c++20"], level, true, hdr);
        let keys = lines(&dump, " rows=");
        assert_eq!(keys.len(), 2, "{level}:\n{dump}");
        for (key, function) in keys.iter().zip(["operator int (*)(S *)()", "operator()(S *)"]) {
            assert!(key.starts_with("keys  key=sat:d("), "{level}:\n{key}");
            assert!(key.contains("::(enclosing parameter)::(lambda #1)"), "{level}:\n{key}");
            assert!(key.contains(&format!("::(lambda #2)::{function} const")), "{level}:\n{key}");
        }
    }
}

/// Every place of a lambda-expression that can hold another one, as the
/// template head, the parameters, the rest of the declarator and the body.
/// `%E` is a call of the inner closure, `%T` its type. The last member says
/// whether a failure there fails the substitution around the lambda.
///
/// The nested lambda of the last body is not the returned expression: level
/// 19 gives such a call the type `void` when its return type holds a third
/// lambda (WP-5700).
const PLACES: [(&str, &str, &str, &str, bool); 15] = [
    ("<class X, %T N = 1>", "X *p", "", "return 0;", true),
    ("<class X, int N = %E>", "X *p", "", "return 0;", true),
    ("<class X, class V = %T>", "X *p", "", "return 0;", true),
    ("<class X> requires (sizeof(%E) != 0)", "X *p", "", "return 0;", true),
    ("<class X, Any<%T> V = int>", "X *p", "", "return 0;", true),
    ("<class X, template <%T> class TT = D0>", "X *p", "", "return 0;", true),
    ("<class X>", "X *p, %T n = 0", "", "return 0;", true),
    ("<class X>", "X *p, int n = %E", "", "return 0;", false),
    ("<class X>", "X *p", "-> %T", "return 0;", true),
    ("<class X>", "X *p", "noexcept(sizeof(%E) != 0)", "return 0;", false),
    ("<class X>", "X *p", "requires (sizeof(%E) != 0)", "return 0;", true),
    ("<class X>", "X *p, [[gnu::aligned(sizeof(%E))]] int n = 0", "", "return 0;", true),
    ("<class X>", "X *p", "", "struct L : K<sizeof(%E)> {}; return L{}.v;", false),
    ("<class X>", "X *p", "", "return sizeof(%E);", false),
    (
        "<class X>",
        "X *p",
        "",
        "(void)[](auto *q) -> decltype(%E) { return 0; }(p); return 0;",
        false,
    ),
];

/// Every kind of declaration that substitutes an expression `%C` of its
/// parameter `T`; `%S` is the expression for `S` itself. The second member
/// is its use for a class without the member `size`.
const DECLARATIONS: [(&str, &str); 10] = [
    (
        "template <class T> constexpr auto f(T *) -> decltype((void)(%C), 0) { return 1; }
constexpr int f(...) { return 0; }
constexpr int a = f((S *)nullptr), c = f((S *)nullptr);",
        "constexpr int b = f((No *)nullptr), d = f((No *)nullptr);",
    ),
    ("template <class T> struct A : K<sizeof(%C)> {};\nA<S> a;", ""),
    ("template <class T> constexpr int V = sizeof(%C);\nconstexpr int a = V<S>;", ""),
    ("template <class T> using al = decltype((void)(%C), 0);\nal<S> a = 0, b = 0;", ""),
    (
        "template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)(%C))> { static constexpr int v = 1; };
constexpr int a = P<S>::v;",
        "constexpr int b = P<No>::v;",
    ),
    (
        "template <class T, class = void> constexpr int V = 0;
template <class T> constexpr int V<T, decltype((void)(%C))> = 1;
constexpr int a = V<S>;",
        "constexpr int b = V<No>;",
    ),
    (
        "template <class T> struct P { static constexpr int v = 0; };
template <> struct P<decltype(%S)> { static constexpr int v = 1; };
constexpr int a = P<int>::v;",
        "",
    ),
    (
        "template <class T> constexpr int V = 0;
template <> constexpr int V<K<sizeof(%S)>> = %S;",
        "",
    ),
    (
        "template <class U> struct M {
  template <class T> static constexpr auto f(T *) -> decltype((void)(%C), 0) { return 1; }
  static constexpr int f(...) { return 0; }
};
constexpr int a = M<int>::f((S *)nullptr);",
        "constexpr int b = M<int>::f((No *)nullptr), c = M<int>::f((No *)nullptr);",
    ),
    (
        "template <class U> struct M {
  template <class T, class = void> struct P { static constexpr int v = 0; };
  template <class T> struct P<T, decltype((void)(%C))> { static constexpr int v = 1; };
};
constexpr int a = M<int>::P<S>::v;",
        "constexpr int b = M<int>::P<No>::v;",
    ),
];

/// A key's name leads back to a closure through each part of a declaration
/// that can hold one, in each kind of declaration: it always ends, and no
/// two keys have one name (spec/ast.md §18.14.6). The run fails otherwise.
#[test]
fn a_closure_in_any_part_of_a_declaration_has_a_finite_name() {
    let inner = [
        ("[](X *) { return 1; }((X *)nullptr)", true),
        ("[](auto *q) -> decltype(q->size) { return 1; }((X *)nullptr)", false),
        (
            "[]<class Y, class W = decltype([](Y *q) { return 1; })>(Y *q) -> decltype(q->size) { return 1; }((X *)nullptr)",
            false,
        ),
    ];
    let dir = scratch("wp5613-places");
    for (i, (head, params, rest, body, soft)) in PLACES.into_iter().enumerate() {
        for (j, (e, always)) in inner.into_iter().enumerate() {
            let lambda = format!("[]{head}({params}) {rest} {{ {body} }}")
                .replace("%T", &format!("decltype({e})"))
                .replace("%E", e);
            let mut text = "\
template <class T> T dv();
struct S { int size; };
struct No {};
template <int N> struct K { static constexpr int v = N; };
template <class T, class U> concept Any = true;
template <int = 0> struct D0 {};
"
            .to_owned();
            for (k, (decl, fails)) in DECLARATIONS.into_iter().enumerate() {
                // Two known failures of other checks: an alias of a lambda
                // with a default argument, an aligned parameter or a local
                // class ("recording suspended"), and a template template
                // parameter's head in a member partial specialization
                // ("selection attempt link").
                if (k == 3 && matches!(i, 6 | 7 | 11 | 12 | 14)) || (k == 9 && i == 5) {
                    continue;
                }
                let fails = if soft || always { fails } else { "" };
                let decl = format!("namespace n{k} {{\n{decl}\n{fails}\n}}\n")
                    .replace("%C", &format!("{lambda}(dv<T *>())"))
                    .replace("%S", &format!("{lambda}((S *)nullptr)"));
                text.push_str(&decl);
            }
            let file = format!("p{i}-{j}.cpp");
            std::fs::write(dir.join(&file), text).unwrap();
            for level in LEVELS {
                let args = ["-std=c++20", level, REFS, KEYS, DUMP, "-fsyntax-only", &file];
                let (dump, _) = run(&dir, &args);
                assert!(!lines(&dump, "keys  key=").is_empty(), "{file} {level}");
            }
        }
    }
}

/// Two overloads can differ only in a part that a key's header has no form
/// for: `...` for the operand of `^^`, a splice or a `throw`, and a closure's
/// ordinal for its body. An attempt that fails on a name no row can hold
/// commits no key there, and the name keeps its line.
#[test]
fn attempts_whose_header_is_not_their_own_commit_no_key() {
    // The differing expressions; `%N` is `na` or `nb`.
    const FORMS: [&str; 12] = [
        "(void)^^T::%N, 0",
        "sizeof(int[requires { ^^T::%N; } ? 1 : -1])",
        "(void)[:^^T::%N:], 0",
        "(void)^^T::template %N<int>, 0",
        "(void)^^T::~%N, 0",
        "(void)^^T::na, (void)(int[]){sizeof(%N)}, 0",
        "(void)^^T::na, (void)(T() ?: sizeof(%N)), 0",
        "(void)^^T::na, (throw sizeof(%N)), 0",
        // The attempt ends before it makes the closure.
        "(void)^^T::na, [] { return sizeof(%N); }, 0",
        "[]<class U>(U) -> decltype((void)^^U::%N, 0) { return 0; }(dv<T>())",
        "[]<class U>(U) -> decltype((void)^^U::na, 0) { return sizeof(%N); }(dv<T>())",
        "[]<class U>(U) -> decltype(sizeof(int[requires { dv<U *>()->U::%N::~%N(); } ? 1 : -1])) \
         { return 0; }(dv<T>())",
    ];
    // Where the signature has it.
    const PLACES: [&str; 5] = [
        "template <class T> constexpr int f(T, decltype(%E) = 0) { return 1; }",
        "template <class T> constexpr auto f(T) -> decltype(%E) { return 1; }",
        "template <class T, decltype(%E) = 0> constexpr int f(T) { return 1; }",
        "template <class T> constexpr int f(T, int (*)(decltype(%E)) = 0) { return 1; }",
        "template <class T> constexpr int f(T) requires (sizeof(%E) > 0) { return 1; }",
    ];
    let dir = scratch("wp5613-shared-header");
    for (i, form) in FORMS.into_iter().enumerate() {
        for (j, place) in PLACES.into_iter().enumerate() {
            let one = |n: &str| place.replace("%E", &form.replace("%N", n));
            let text = format!(
                "template <class T> T dv();\nstruct S {{ int size; }};\n\
                 struct na {{ int a; }};\nstruct nb {{ int a, b; }};\n{}\n{}\n\
                 constexpr int f(...) {{ return 0; }}\n\
                 static_assert(f(S{{}}) == 0);\nstatic_assert(f(S{{}}) == 0);\n",
                one("na"),
                one("nb"),
            );
            let file = format!("h{i}-{j}.cpp");
            std::fs::write(dir.join(&file), text).unwrap();
            for level in LEVELS {
                // A constraint has its own key. At level 19 it is checked after
                // the signature, and the attempt that fails on it still
                // commits one with this header (WP-5665).
                if j == 4 && matches!(i, 5 | 7) && level != LEVELS[0] {
                    continue;
                }
                let std = ["-std=c++26", "-freflection", level, "-fsyntax-only"];
                let (dump, _) = run(&dir, &[&std[..], &[REFS, KEYS, DUMP, &file]].concat());
                if j != 4 {
                    assert!(!dump.contains("keys  key=deduce:f("), "{file} {level}:\n{dump}");
                    assert!(dump.contains("frame=discarded-no-key"), "{file} {level}:\n{dump}");
                }
            }
        }
    }
}

/// The mark of a failed reflected name is of the attempt it failed in. Each
/// `q` and `Q` here goes on after a nested attempt that failed so, and then
/// fails on a name of its own: it keeps its key, although the header prints
/// `...` for the `throw`. The key counts the nested attempt that left none; a
/// partial specialization keeps one, with a row for the name (WP-5560).
#[test]
fn a_failed_reflected_name_in_a_nested_attempt_leaves_the_outer_key() {
    const NESTED: [&str; 3] = [
        "template <class X> auto g(X) -> decltype((void)^^X::na, 1);\nconstexpr char g(...) { return 0; }",
        "template <class X> auto g(X) -> decltype(sizeof(int[requires { ^^X::na; } ? 1 : -1]));\n\
         constexpr char g(...) { return 0; }",
        "template <class X, class = void> struct P { using type = char; };\n\
         template <class X> struct P<X, decltype((void)^^X::na)> { using type = int; };\n\
         template <class X> auto g(X) -> typename P<X>::type;",
    ];
    // In an overload set, and in a requirement that catches it.
    const USES: [&str; 2] =
        ["(void)g(dv<T>())", "(void)sizeof(int[requires { g(dv<T>()); } ? 1 : -1])"];
    let dir = scratch("wp5613-nested-reflection");
    for (i, nested) in NESTED.into_iter().enumerate() {
        for (j, used) in USES.into_iter().enumerate() {
            let text = format!(
                "template <class T> T dv();\nstruct S {{ int size; }};\n{nested}\n\
                 template <class T> auto q(T t) -> decltype({used}, (throw 0), t.nope);\n\
                 constexpr int q(...) {{ return 0; }}\nstatic_assert(q(S{{}}) == 0);\n\
                 template <class T, class = void> struct Q {{}};\n\
                 template <class T> struct Q<T, decltype({used}, (throw 0), (void)T::nope)> {{}};\n\
                 Q<S> o;\n"
            );
            let file = format!("n{i}-{j}.cpp");
            std::fs::write(dir.join(&file), text).unwrap();
            for level in LEVELS {
                let std = ["-std=c++26", "-freflection", level, "-fsyntax-only"];
                let (dump, _) = run(&dir, &[&std[..], &[REFS, KEYS, DUMP, &file]].concat());
                assert!(!dump.contains("keys  key=deduce:g("), "{file} {level}:\n{dump}");
                for key in ["deduce:q(", "partial:Q@"] {
                    let row = lines(&dump, &format!("keys  key={key}"));
                    let row: Vec<_> = row.iter().filter(|r| r.contains(" rows=")).collect();
                    assert_eq!(row.len(), 1, "{file} {level} {key}:\n{dump}");
                    // `behind-failure=1` between them for `q`'s `t` (WP-5745).
                    let account = row[0].split_once(" failed ").map_or("", |(_, a)| a);
                    // A requirement charges the callers of `g` itself.
                    let cert = if i == 2 && j == 0 { "cert=1" } else { "cert=0" };
                    assert!(account.ends_with(cert), "{file} {level}: {}", row[0]);
                }
                let row = lines(&dump, "keys  key=partial:P@");
                let row = row.iter().find(|r| r.contains(" rows="));
                let whole = |r: &&str| r.ends_with("rows=1 unaccounted=0 failed cert=1");
                assert_eq!(row.is_some_and(|r| whole(&&**r)), i == 2, "{file} {level}: {row:?}");
            }
        }
    }
}

/// The answer of each of these depends on an attempt without a key, whose name
/// is in no table: the caller's key counts a miss and is no certificate
/// (spec/ast.md §18.14.12). A partial specialization that fails on the operand
/// alone does have a key, with a row for the name: that key is a certificate,
/// and so is its caller's, as without the `^^` (WP-5560).
#[test]
fn the_caller_of_an_attempt_without_a_key_counts_a_miss() {
    // What ends the attempt.
    const ENDS: [&str; 6] = [
        "(void)^^X::na",
        "(void)[:^^X::na:]",
        "(void)^^X::na, [] {}",
        "[] {}, (void)^^X::na",
        "(void)^^X::size, (void)sizeof(int[requires { ^^X::na; } ? 1 : -1])",
        "[]<class U>(U) -> decltype((void)^^U::na) {}(dv<X>())",
    ];
    const ATTEMPTS: [&str; 2] = [
        "template <class X> auto g(X) -> decltype(%E, 1);\nconstexpr char g(...) { return 0; }",
        "template <class X, class = void> struct P { using type = char; };\n\
         template <class X> struct P<X, decltype(%E, void())> { using type = int; };\n\
         template <class X> auto g(X) -> typename P<X>::type;",
    ];
    const CALLERS: [(&str, &str); 6] = [
        ("alias:", "template <class T> using A = decltype(g(dv<T>()));\nA<S> a;"),
        ("default:", "template <class T, class U = decltype(g(dv<T>()))> struct Q {};\nQ<S> q;"),
        ("nttp-type:", "template <class T, decltype(g(dv<T>())) N = 0> struct Q {};\nQ<S> q;"),
        ("sat:", "template <class T> concept K = sizeof(g(dv<T>())) == 1;\nstatic_assert(K<S>);"),
        (
            "partial:Q",
            "template <class T, class = void> struct Q;\n\
             template <class T> struct Q<T, decltype((void)g(dv<T>()))> {};\nQ<S> q;",
        ),
        (
            "deduce:q",
            "template <class T> auto q(T t) -> decltype(g(t), t.nope);\n\
             constexpr int q(...) { return 0; }\nstatic_assert(q(S{}) == 0);",
        ),
    ];
    let dir = scratch("wp5613-lost-attempt");
    for (i, end) in ENDS.into_iter().enumerate() {
        for (j, attempt) in ATTEMPTS.into_iter().enumerate() {
            for (k, (key, caller)) in CALLERS.into_iter().enumerate() {
                let text = format!(
                    "template <class T> T dv();\nstruct S {{ int size; }};\n{}\n{caller}\n",
                    attempt.replace("%E", end)
                );
                let file = format!("c{i}-{j}-{k}.cpp");
                std::fs::write(dir.join(&file), text).unwrap();
                for level in LEVELS {
                    let std = ["-std=c++26", "-freflection", level, "-fsyntax-only"];
                    let (dump, _) = run(&dir, &[&std[..], &[REFS, KEYS, DUMP, &file]].concat());
                    let row = lines(&dump, &format!("keys  key={key}"));
                    let row = row.iter().find(|r| r.contains(" rows="));
                    // An attempt that makes a closure has none (WP-5696).
                    if key == "deduce:q" && matches!(i, 3 | 5) {
                        assert!(row.is_none(), "{file} {level}:\n{dump}");
                        continue;
                    }
                    let Some(row) = row else { panic!("{file} {level}: no key\n{dump}") };
                    let named = lines(&dump, "keys  key=partial:P@");
                    let named =
                        named.iter().any(|r| r.ends_with("rows=1 unaccounted=0 failed cert=1"));
                    assert_eq!(named, j == 1 && i < 2, "{file} {level}:\n{dump}");
                    let account = if named { " unaccounted=0 " } else { " unaccounted=1 " };
                    assert!(row.contains(account), "{file} {level}: {row}");
                    assert_eq!(row.ends_with("cert=1"), named, "{file} {level}: {row}");
                }
            }
        }
    }
}

/// The certificate of such a caller is true (§18.14.12). Whatever changes the
/// caller's answer changes a row of the caller's key or of the failed key it
/// delegates to; what no row names changes neither rows nor answer.
#[test]
fn the_certified_caller_of_a_failed_partial_changes_only_with_its_rows() {
    // The class, and the answer: the primary's `char` or the partial's `int`.
    // No class moves `S`, whose position is in the rows.
    const CLASSES: [(&str, usize, bool); 9] = [
        ("struct S { int size, na; };", 4, true),
        ("struct S { int size; static int na(); };", 4, true),
        ("struct S : B { int size; };", 4, true),
        ("struct S { int size; friend int g(S); };", 4, true),
        // It fails in another way: another row, the same answer.
        ("struct S { private: int na; };", 1, true),
        ("struct S { using na = int; };", 1, true),
        // The row of the call lists every function its lookup saw.
        ("struct S { int size; }; int g(int);", 1, true),
        ("struct S { int size, nb; };", 1, false),
        ("struct S { int zize; };", 1, false),
    ];
    let dir = scratch("wp5560-true-caller");
    for (e, end) in ["(void)^^X::na", "(void)[:^^X::na:]"].into_iter().enumerate() {
        for level in LEVELS {
            // The rows of the two keys, and the caller's account.
            let read = |file: &str, class: &str, size: usize| {
                let text = format!(
                    "template <class T> T dv(); struct B {{ int na; }};\n{class}\n\
                     template <class X, class = void> struct P {{ using type = char; }};\n\
                     template <class X> struct P<X, decltype({end}, void())> {{ using type = int; }};\n\
                     template <class X> auto g(X) -> typename P<X>::type;\n\
                     template <class T> using A = decltype(g(dv<T>()));\n\
                     static_assert(sizeof(A<S>) == {size});\n"
                );
                std::fs::write(dir.join(file), text).unwrap();
                let std = ["-std=c++26", "-freflection", level, "-fsyntax-only"];
                let (dump, _) = run(&dir, &[&std[..], &[REFS, KEYS, DUMP, file]].concat());
                let own = |l: &&str| {
                    !l.starts_with("keys")
                        && [" key=alias:A@", " key=partial:P@"].iter().any(|k| l.contains(k))
                };
                let rows: Vec<String> = dump.lines().filter(own).map(str::to_owned).collect();
                let account = lines(&dump, "keys  key=alias:A@");
                let cert = account.iter().any(|l| l.contains(" rows=") && l.ends_with("cert=1"));
                assert!(cert, "{file} {level}:\n{dump}");
                rows
            };
            let before = read(&format!("t{e}.cpp"), "struct S { int size; };", 1);
            assert_eq!(before.len(), 3, "{level}: {before:?}");
            for (i, (class, size, changes)) in CLASSES.into_iter().enumerate() {
                let after = read(&format!("t{e}-{i}.cpp"), class, size);
                assert_eq!(after != before, changes, "{class} {level}:\n{before:?}\n{after:?}");
            }
        }
    }
}

/// The key of a requires-clause leads to that of the concept it names, which
/// has a row for the reflected name. While that key was missing, `g`'s two
/// keys were certified over no row at all, although `na` decides (WP-5805).
/// None is a certificate where the class has `na` either: WP-5645 certifies no
/// constraint over a class in a unit with a reflection (WP-6098).
#[test]
fn a_requires_clause_relies_on_the_key_of_its_concept() {
    let dir = scratch("wp5805-concept-key");
    for (i, operand) in ["^^T::na", "[:^^T::na:]"].into_iter().enumerate() {
        for (j, class) in ["int zz;", "int zz; int na;"].into_iter().enumerate() {
            let text = format!(
                "struct X {{ {class} }};\n\
                 template <class T> concept C = requires {{ {operand}; }};\n\
                 template <class T> int g() requires C<T> {{ return 1; }}\n\
                 template <class T> int g() requires (!C<T>) {{ return 2; }}\n\
                 int use() {{ return g<X>(); }}\n"
            );
            let file = format!("w{i}-{j}.cpp");
            std::fs::write(dir.join(&file), text).unwrap();
            for level in LEVELS {
                let std = ["-std=c++26", "-freflection", level, "-fsyntax-only"];
                let (dump, _) = run(&dir, &[&std[..], &[REFS, KEYS, DUMP, &file]].concat());
                let rows = |key: &str| {
                    dump.lines()
                        .any(|l| l.contains("'na' -> ") && l.contains(&format!(" key={key}")))
                };
                assert!(rows("sat:C@"), "{file} {level}:\n{dump}");
                for key in ["sat:C@", "sat:g@3:24", "sat:g@4:24"] {
                    let has = |what: &str| {
                        lines(&dump, &format!("keys  key={key}")).iter().any(|l| l.contains(what))
                    };
                    assert!(has(" rows=") && has(" cert=0"), "{file} {level} {key}:\n{dump}");
                    assert_eq!(
                        has(" delegation=sat:C@"),
                        key != "sat:C@",
                        "{file} {level}:\n{dump}"
                    );
                }
            }
        }
    }
}

/// Pins the account of a unit with errors: `sizeof` of a `void` operand breaks
/// the constraint of a closure, which is then not checked. The name in it was
/// not read and counts as unaccounted, so the key of the clause around the
/// closure is no certificate. `na` and `nb` change neither error nor key.
/// The other unaccounted name stands for the generic lambda, whose clause
/// WP-5645 does not judge.
#[test]
fn a_broken_closure_constraint_leaves_its_name_unaccounted() {
    let dir = scratch("wp5560-broken-constraint");
    for (i, members) in ["int size;", "int size; static int na, nb;"].into_iter().enumerate() {
        let f = |name: &str| {
            format!(
                "template <class T> constexpr int f(T t) requires (sizeof([]<class U>(U p) \
                 requires (sizeof((void)[:^^U::{name}:]) > 0) {{ return 0; }}(t)) > 0) {{ return 1; }}\n"
            )
        };
        let text = format!(
            "struct S {{ {members} }};\n{}{}constexpr int f(...) {{ return 0; }}\n\
             static_assert(f(S{{}}) == 0);\n",
            f("na"),
            f("nb")
        );
        let file = format!("b{i}.cpp");
        std::fs::write(dir.join(&file), text).unwrap();
        for level in LEVELS {
            let out = Command::new(kilnpp())
                .args([TARGET, "-std=c++26", "-freflection", level, "-fsyntax-only"])
                .args([REFS, KEYS, DUMP, &file])
                .current_dir(&dir)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(1), "{file} {level}");
            let (dump, err) =
                (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            let errors: Vec<&str> =
                err.lines().filter_map(|l| l.split_once(" error: ").map(|(_, e)| e)).collect();
            let void = "invalid application of 'sizeof' to an incomplete type 'void'";
            assert_eq!(errors, [void, void, "call to 'f' is ambiguous"], "{file} {level}:\n{err}");
            for (line, name) in [(2, "na"), (3, "nb")] {
                let key = lines(&dump, &format!("keys  key=sat:f@{line}:34<S> "));
                assert!(
                    key.iter().any(|l| l.ends_with(" rows=1 unaccounted=2 cert=0")),
                    "{file} {level}: {key:?}"
                );
                let silent = format!(" expr '{name}'");
                assert!(
                    key.iter().any(|l| l.contains(" unaccounted-silent=") && l.ends_with(&silent)),
                    "{file} {level}: {key:?}"
                );
            }
        }
    }
}

/// Pins a known gap (WP-6011): an equal second attempt marks the key
/// `diverged` when a row of it names a specialization over the attempt's own
/// closure (`fr<closure>`), although nothing changed between the two calls.
/// The lambda is no template and its return type is written: a key over the
/// class of another one counts a miss anyway (WP-5645).
#[test]
fn an_equal_attempt_with_a_row_over_its_closure_marks_the_key() {
    let once = "inline int use() { return f(S{}); }";
    // Two calls in one full-expression would be one attempt.
    let twice = format!("{once}\ninline int again() {{ return f(S{{}}); }}");
    for (calls, account) in
        [(once, "rows=1 unaccounted=0 cert=1"), (&*twice, "rows=1 unaccounted=1 diverged cert=0")]
    {
        let hdr = format!(
            "struct S {{ int size; }};\n\
             template <class A> int fr(A);\n\
             template <class X> struct D {{ template <class Z> requires (sizeof(fr(X())) > 0) static int g(Z); }};\n\
             template <class T> auto f(T t) -> decltype(D<decltype([](int p) -> int {{ return p; }})>::g(t), t.nope);\n\
             constexpr int f(...) {{ return 0; }}\n{calls}\n"
        );
        for level in LEVELS {
            let dump = dump_each_way("wp5613-own-row", &["-std=c++20"], level, true, &hdr);
            let rows = lines(&dump, " rows=");
            assert_eq!(rows.len(), 1, "{level} {calls}:\n{dump}");
            assert!(rows[0].starts_with("keys  key=sat:D<"), "{level}: {}", rows[0]);
            assert!(rows[0].ends_with(account), "{level} {calls}: {}", rows[0]);
        }
    }
}

const REFLECT: [&str; 2] = ["-std=c++26", "-freflection"];

/// WP-6252, WP-5932 ([expr.prim.req.general]/5): a declared type whose
/// requirement fails for `N` and holds for `S`. The checks of the table stop
/// neither the unit that instantiates it nor one that restores it.
#[test]
fn a_failed_requirement_in_a_declared_type_passes_the_checks() {
    let mut hdr = String::from(
        "struct N { int ok; }; struct S { int ok, zz; using ty = int; S me(); };\n\
         template<bool> struct Q {}; inline int any(...) { return 0; } inline int use() { return 0; }\n",
    );
    let requirements = [
        "{ ^^T::zz; }",
        "{ T::zz; }",
        "{ typename T::ty; }",
        "{ any(T::ok, ^^T::zz, T::ok); }",
        "{ T::ok; T::zz; ^^T::zz; sizeof(typename T::ty); }",
        "{ requires requires { ^^T::zz; }; }",
        "{ requires (sizeof(^^T::zz) > 0) || true; T::ok; }",
        "{ requires true || (sizeof(T::zz) > 0); }",
        "(T t) { t.me().ok; }",
        "(int (*a)[sizeof(T::ok)], int (*b)[sizeof(T::zz)]) { ^^T::ok; }",
    ];
    for (n, requirement) in requirements.iter().enumerate() {
        hdr += &"namespace n% {
template<class T> int f(int (*)[R ? 1 : 2]) { return 0; }
template<class T> int g(Q<R> *) { return 0; }
template<class T> int h(decltype([](Q<R> *) {}) *) { return 0; }
template<class T> int v[R ? 1 : 2];
template<class T> int l() { int a[R ? 1 : 2]; return sizeof(a); }
template<class T> struct D {
  D(int (*)[R ? 1 : 2]) {}
  void m(int (*)[R ? 1 : 2]) {}
  int d[R ? 1 : 2]; static int s[R ? 1 : 2]; using t = int[R ? 1 : 2];
};
inline int x = f<N>(0) + f<S>(0) + g<N>(0) + g<S>(0) + h<N>(0) + h<S>(0) + *v<N> + *v<S> + l<N>() + l<S>();
inline D<N> dn(0); inline D<S> ds(0);
}
"
        .replace('%', &n.to_string())
        .replace('R', &format!("requires {requirement}"));
    }
    for (level, keys) in LEVELS.into_iter().flat_map(|l| [(l, false), (l, true)]) {
        dump_each_way("failed-requirement", &REFLECT, level, keys, &hdr);
    }
}

/// A parameter of a lambda whose type names a member of a template argument,
/// with and without `^^`: the lambda stands in a function's signature, an
/// alias, a default template argument or a concept (WP-6252, WP-6414).
#[test]
fn a_lambda_parameter_outside_a_body_passes_the_checks() {
    let mut hdr = String::from(
        "struct N { static int ok; }; struct S { static int ok; }; inline int use() { return 0; }\n",
    );
    for (n, name) in ["T::ok", "^^T::ok"].into_iter().enumerate() {
        hdr += &"namespace n% {
template<class T> int f(decltype([](int (*)[sizeof(E)]) {}) *) { return 0; }
template<class T> int g(T *, decltype([] { int a[sizeof(E)]; }) *) { return 0; }
template<class T> using A = decltype([](int (*)[sizeof(E)]) {});
template<class T, class U = decltype([](int (*)[sizeof(E)]) {})> struct D {};
template<class T, class U = decltype([](int (*)[sizeof(E)]) {})> int h() { return 0; }
template<class T> concept C = sizeof([](int (*)[sizeof(E)]) {}) > 0;
template<class T> requires C<T> int k() { return 0; }
template<class T> int all() {
  A<T> *a = nullptr; D<T> d;
  return f<T>(nullptr) + g((T *)nullptr, nullptr) + h<T>() + k<T>() + sizeof(a) + sizeof(d);
}
inline int x = all<N>() + all<S>();
}
"
        .replace('%', &n.to_string())
        .replace('E', name);
    }
    for (level, keys) in LEVELS.into_iter().flat_map(|l| [(l, false), (l, true)]) {
        dump_each_way("lambda-parameter", &REFLECT, level, keys, &hdr);
    }
}

/// WP-6252 (spec/ast.md §18.14.15): an alias over a requires-expression where
/// another name fails for each argument. The check of the alias's rows does
/// not ask the key of one for a name that it skipped.
#[test]
fn an_alias_whose_names_fail_for_different_arguments_passes_the_checks() {
    use std::fmt::Write as _;

    let mut hdr = String::from(
        "struct No {}; struct S { int a, b; using ty = S; }; struct A { int a; using ty = No; };\n\
         struct B { int b; using ty = A; }; inline int use() { return 0; }\n",
    );
    let requirements = [
        "^^T::ty::a;",
        "^^T::a; ^^T::b;",
        "^^T::b; ^^T::a;",
        "T::ty::a;",
        "T::a; T::b;",
        "sizeof(T::a) + sizeof(T::b);",
    ];
    for (n, requirement) in requirements.iter().enumerate() {
        write!(
            hdr,
            "namespace n{n} {{ template<class T> using X = int[requires {{ {requirement} }} ? 1 : 2];
template<class T> struct D {{ X<T> x; }};
inline X<S> s; inline X<No> n; inline X<A> a; inline X<B> b; inline D<S> ds; inline D<A> da; }}\n"
        )
        .unwrap();
    }
    for level in LEVELS {
        dump_each_way("alias-failed-requirement", &REFLECT, level, true, &hdr);
    }
}
