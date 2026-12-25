//! What a deduction guide computes has no row, so a key that asks for class
//! template argument deduction counts it (spec/ast.md §18.14.11, WP-6475).
//! Each program is compiled with and without `-DSPEC`, which adds an explicit
//! specialization and changes the answer.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use scratch::scratch;

/// The dump of `file` and what the compiler says beside it.
fn run(dir: &Path, level: &str, extra: &[&str], file: &str) -> (String, String) {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-fsyntax-only"])
        .args(["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"])
        .arg(format!("-fclang-compat={level}"))
        .args(extra)
        .arg(file)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{file}, level {level}, {extra:?}:\n{stderr}");
    (String::from_utf8(out.stdout).unwrap(), stderr)
}

fn dump(dir: &Path, level: &str, extra: &[&str], source: &str) -> String {
    std::fs::write(dir.join("a.cpp"), source).unwrap();
    run(dir, level, extra, "a.cpp").0
}

/// Whether the key whose text starts with `of` is certified.
fn certified(dump: &str, of: &str) -> bool {
    let start = format!("keys  key={of}@");
    let key = dump.lines().find(|l| l.starts_with(&start) && l.contains(" rows="));
    key.unwrap_or_else(|| panic!("{dump}")).ends_with(" cert=1")
}

/// Which guide class template argument deduction chose has no row, so a key
/// that asks for one counts it, unless the guide only puts names together:
/// another value of `v<int>` changes the class, and nothing leads to `v`. It
/// counts as well when the same deduction was done before.
#[test]
fn a_guide_that_computes_a_type_is_counted() {
    let dir = scratch("guide-reads");
    let any = "template<class T> struct G { template<class U> G(U); using type = T; };\n";
    let one = "template<class T> struct G { G(int); using type = T; };\n";
    for (guide, certified) in [
        (format!("{any}template<class U> G(U) -> G<IC<v<U>>>;"), false),
        (format!("{any}template<class U, class V = IC<v<U>>> G(U) -> G<V>;"), false),
        (format!("{one}G(int) -> G<IC<v<int>>>;"), false),
        (
            "template<class T, int N = v<T>> struct G { G(T); using type = IC<N>; };".to_owned(),
            false,
        ),
        (format!("{any}template<class U> G(U) -> G<IC<sizeof(U)>>;"), false),
        (format!("{any}template<class U> G(U) -> G<Same<U>>;"), true),
        (
            "template<class T, class U = Same<T>> struct G { G(T); using type = U; };".to_owned(),
            true,
        ),
    ] {
        for early in ["", "static_assert(decltype(G(0))::type::value > 0);"] {
            let source = format!(
                "template<class T> constexpr int v = 1;\n\
                 #ifdef SPEC\ntemplate<> constexpr int v<int> = 2;\n#endif\n\
                 template<int N> struct IC {{ static constexpr int value = N; }};\n\
                 template<class T> struct Same {{ static constexpr int value = 1; }};\n\
                 {guide}\n{early}\n\
                 template<class T> struct S : IC<decltype(G(T()))::type::value> {{ }};\n\
                 S<int> x;\n"
            );
            for level in ["22", "19"] {
                for flags in [&[][..], &["-DSPEC"]] {
                    let text = dump(&dir, level, flags, &source);
                    let found = certified(&text, "base-clause:S");
                    assert_eq!(found, certified, "{level} {flags:?}\n{source}\n{text}");
                }
            }
        }
    }
}
