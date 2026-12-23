//! WP-5613: the written-reference table of names inside a partial
//! specialization's argument list ([temp.spec.partial.general];
//! spec/ast.md §18.4, §18.9.4, §18.14.6), where the argument is a closure
//! call, an `offsetof` or a reflect-expression, and the same loss of a key in
//! a function template's signature.
//!
//! Every program is read as text, through a PCH snapshot and through a
//! module image, at compatibility levels 22 and 19, with keys off and on.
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
/// from a PCH snapshot and from a module image: the same each time, except
/// for the discarded-only marks, which a snapshot does not carry (§18.14.14).
fn dump_each_way(name: &str, std: &[&str], level: &str, keys: bool, hdr: &str) -> String {
    let dir = scratch(&format!("{name}-{}-{keys}", &level[15..]));
    let main = "int main() { return use(); }\n";
    std::fs::write(dir.join("hdr.h"), hdr).unwrap();
    std::fs::write(dir.join("text.cpp"), format!("#include \"hdr.h\"\n{main}")).unwrap();
    std::fs::write(dir.join("pch.cpp"), format!("// the PCH\n{main}")).unwrap();
    std::fs::write(dir.join("import.cpp"), format!("import m;\n{main}")).unwrap();
    std::fs::write(
        dir.join("m.cppm"),
        "module;\nexport module m;\nexport {\n#include \"hdr.h\"\n}\n",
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
        pch,
        unmarked(&text),
        "{name} {level} keys={keys}: the PCH's table is not the text's"
    );
    let _ = with(&["--precompile", "m.cppm", "-o", "m.pcm"]);
    let (import, _) = with(&["-fsyntax-only", DUMP, "-fmodule-file=m=m.pcm", "import.cpp"]);
    assert_eq!(import, text, "{name} {level} keys={keys}: the image's table is not the text's");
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

/// The operand's name has no entry: the key of the match it rejects and
/// that of the match it lets through each count a miss.
#[test]
fn reflected_name_in_a_partial_argument_leaves_no_complete_key() {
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
                &["spec-miss  hdr.h:3:27 spec=P@hdr.h:3:27 frame=keyless-frame"]
            };
            assert_eq!(lines(&dump, "spec-miss"), misses, "{level} keys={keys}:\n{dump}");
            if keys {
                let rows = [
                    "keys  key=partial:P@hdr.h:3:27<S, void> rows=0 unaccounted=1 cert=0",
                    "keys  key=partial:P@hdr.h:3:27<int, void> rows=0 unaccounted=1 failed cert=0",
                ];
                assert_eq!(lines(&dump, " rows="), rows, "{level}:\n{dump}");
            }
        }
    }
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
            keys[0].ends_with("#signature/e1 rows=3 unaccounted=1 failed cert=0"),
            "{level}:\n{dump}"
        );
    }
}
