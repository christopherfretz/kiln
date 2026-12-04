//! WP-4306: clang `Decl::isWeakImported` for the `availability`
//! attribute. A variable or function whose attribute for the target
//! introduces it after the target's API level (not `strict`) is a weak
//! import: a declaration the unit does not define is an `extern_weak`
//! reference, through a redeclaration, a function or member function
//! template specialization and `extern "C"`. One introduced at or before
//! the level, one for another platform, a defined function or variable,
//! and every declaration of a triple without an API level stay strong.
//!
//! The declarations' linkage is checked on every Android triple below,
//! against the levels each declaration names, and, where `clang++-22` /
//! `clang++-19` are installed, against theirs (kiln with
//! `-fclang-compat=19` for the latter). Whole modules are not compared:
//! kiln emits a `*-linux-gnu` triple and its target attributes for an
//! Android target (WP-4334), the rest of the IR is the `ir` tests'.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

/// The declarations: each symbol, and the API level its attribute
/// introduces it at (`None`: never a weak import).
const SRC: &str = "\
void f() __attribute__((availability(android, introduced=33)));
void g() __attribute__((availability(android, introduced=29)));
void eq() __attribute__((availability(android, introduced=31)));
extern int v __attribute__((availability(android, introduced=33)));
void h() __attribute__((availability(android, introduced=33)));
void h() {}
void r() __attribute__((availability(android, introduced=29)));
void r() __attribute__((availability(android, introduced=33)));
void q();
void q() __attribute__((availability(android, introduced=33)));
template <class T> void tf() __attribute__((availability(android, introduced=33)));
template <class T> struct TP { static void m() __attribute__((availability(android, introduced=33))); };
extern int w __attribute__((availability(android, introduced=33)));
int w = 1;
void o() __attribute__((availability(ios, introduced=33)));
void p() __attribute__((availability(android, introduced=33, deprecated=34)));
extern \"C\" void c() __attribute__((availability(android, introduced=33)));
void at() __attribute__((availability(android, introduced=33)));
void minor() __attribute__((availability(android, introduced=33.1)));
extern int u __attribute__((availability(android, introduced=34)));
int use() {
  f(); g(); eq(); h(); r(); q(); tf<int>(); TP<int>::m(); o(); p(); c();
  at(); minor();
  return v + w + u;
}
";

/// `(symbol, introduced)`: `r`'s mismatched redeclaration drops both
/// attributes (`-Wavailability`), so neither applies, as in clang; `h`
/// and `w` are defined, `o` is for iOS.
const DECLS: [(&str, Option<(u32, u32)>); 17] = [
    ("_Z1fv", Some((33, 0))),
    ("_Z1gv", Some((29, 0))),
    ("_Z2eqv", Some((31, 0))),
    ("v", Some((33, 0))),
    ("_Z1hv", None),
    ("_Z1rv", None),
    ("_Z1qv", Some((33, 0))),
    ("_Z2tfIiEvv", Some((33, 0))),
    ("_ZN2TPIiE1mEv", Some((33, 0))),
    ("w", None),
    ("_Z1ov", None),
    ("_Z1pv", Some((33, 0))),
    ("c", Some((33, 0))),
    ("_Z2atv", Some((33, 0))),
    ("_Z5minorv", Some((33, 1))),
    ("u", Some((34, 0))),
    ("_Z3usev", None),
];

const TRIPLES: [&str; 11] = [
    "aarch64-linux-android21",
    "aarch64-linux-android29",
    "aarch64-linux-android31",
    "aarch64-linux-android33",
    "aarch64-linux-android35",
    "x86_64-linux-android21",
    "x86_64-linux-android31",
    "x86_64-linux-android34",
    "aarch64-linux-android",
    "aarch64-linux-gnu",
    "x86_64-linux-gnu",
];

/// The triple's API level (`android33` is 33.0).
fn level(triple: &str) -> Option<(u32, u32)> {
    let env = triple.rsplit('-').next()?.strip_prefix("android")?;
    env.parse().ok().map(|l| (l, 0))
}

/// Every `@symbol` the module declares or defines, with whether it is
/// `extern_weak`.
fn linkage(ll: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for l in ll.lines() {
        let (name, weak) = if let Some(rest) = l.strip_prefix('@') {
            let Some((n, rhs)) = rest.split_once(" = ") else { continue };
            (n, rhs.starts_with("extern_weak "))
        } else if l.starts_with("declare ") || l.starts_with("define ") {
            let Some(at) = l.find(" @") else { continue };
            let n = &l[at + 2..];
            (&n[..n.find('(').unwrap_or(n.len())], l.starts_with("declare extern_weak "))
        } else {
            continue;
        };
        out.push((name.to_owned(), weak));
    }
    out.sort();
    out
}

/// Compiles [`SRC`] for `triple` to IR with `cmd`: the declarations'
/// linkage.
fn compile(dir: &Path, cmd: &Path, triple: &str, extra: &[&str]) -> Vec<(String, bool)> {
    let o = Command::new(cmd)
        .args(["-std=c++26", "-S", "-emit-llvm", "-O0", "-o", "-", "-w"])
        .arg(format!("--target={triple}"))
        .args(extra)
        .arg("t.cpp")
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{} {triple} {extra:?}:\n{stderr}", cmd.display());
    linkage(&String::from_utf8_lossy(&o.stdout))
}

#[test]
fn not_yet_introduced_declarations_are_weak_imports() {
    let d = scratch("availability-weak");
    std::fs::write(d.join("t.cpp"), SRC).unwrap();
    let kiln = kilnpp();
    let oracles: Vec<(&str, &[&str])> =
        [("clang++-22", &[][..]), ("clang++-19", &["-fclang-compat=19"][..])]
            .into_iter()
            .filter(|(c, _)| have(c))
            .collect();
    for triple in TRIPLES {
        let got = compile(&d, &kiln, triple, &[]);
        let at = level(triple);
        for (sym, introduced) in DECLS {
            let want = matches!((at, introduced), (Some(l), Some(i)) if l < i);
            let weak = got.iter().find(|(n, _)| n == sym).map(|&(_, w)| w);
            assert_eq!(weak, Some(want), "{triple}: @{sym} extern_weak\n{got:?}");
        }
        assert_eq!(got.len(), DECLS.len(), "{triple}: {got:?}");
        for (oracle, compat) in &oracles {
            let want = compile(&d, Path::new(oracle), triple, &[]);
            let got = compile(&d, &kiln, triple, compat);
            assert_eq!(got, want, "{triple}: kiln {compat:?} vs {oracle}");
        }
    }
}
