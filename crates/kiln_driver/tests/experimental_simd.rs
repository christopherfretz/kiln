//! libstdc++'s `<experimental/simd>` (Parallelism TS 2) used through
//! `kiln++`, with every libstdc++ found here: `simd` befriends the
//! specializations of `__data` without repeating their `constexpr`
//! ([temp.friend]/1.3, spec/sema-class.md; WP-5928).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

/// Construction (from a generator and a broadcast), arithmetic, `reduce`,
/// masks, `where` expressions and loads and stores.
const USE: &str = r#"
#include <experimental/simd>
#include <cstdio>
namespace s = std::experimental;
template <class V> int check() {
  constexpr int n = int(V::size());
  V a([](auto i) { return typename V::value_type(int(i)); });
  V b = 2;
  V c = a * b + 1;
  if (s::reduce(c) != n * n) return 1;
  auto m = a > 1;
  if (s::popcount(m) != n - 2 || s::none_of(!m)) return 2;
  s::where(m, a) = 0;
  if (s::reduce(a) != 1) return 3;
  s::where(!m, b) += 3;
  if (b[0] != 5 || b[1] != 5 || s::hmax(b) != 5 || s::reduce(b) != 2 * n + 6) return 4;
  typename V::value_type buf[n];
  c.copy_to(buf, s::element_aligned);
  if (buf[1] != 3 || !s::all_of(V(buf, s::element_aligned) == c)) return 5;
  return 0;
}
int main() {
  int r = check<s::native_simd<float>>() * 10 + check<s::fixed_size_simd<int, 8>>();
  std::printf("%d\n", r);
  return r;
}
"#;

/// The driver options that select each libstdc++ with the header: the
/// system's GCC installations, and the one of `KILN_GCC`.
fn libraries() -> Vec<String> {
    let mut v = Vec::new();
    let gcc = PathBuf::from(format!("/usr/lib/gcc/{}-linux-gnu", std::env::consts::ARCH));
    for e in std::fs::read_dir(gcc).into_iter().flatten().flatten() {
        let header = Path::new("/usr/include/c++").join(e.file_name()).join("experimental/simd");
        if header.exists() && e.path().join("crtbegin.o").exists() {
            v.push(format!("--gcc-install-dir={}", e.path().display()));
        }
    }
    if let Some(gcc) = std::env::var_os("KILN_GCC").map(PathBuf::from)
        && let Some(tree) = gcc.parent().and_then(Path::parent)
        && tree.join("lib/gcc").is_dir()
    {
        v.push(format!("--gcc-toolchain={}", tree.display()));
    }
    v
}

#[test]
fn simd_compiles_and_runs_with_every_libstdcxx() {
    let libraries = libraries();
    if libraries.is_empty() {
        eprintln!("skipping: no libstdc++ with <experimental/simd>");
        return;
    }
    let dir = scratch("experimental-simd");
    std::fs::write(dir.join("use.cpp"), USE).unwrap();
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    // One library after the other; the two levels of each at the same time.
    for (i, lib) in libraries.iter().enumerate() {
        let run = |level: &str| {
            let exe = dir.join(format!("use-{i}-{level}"));
            let o = Command::new(&kilnpp)
                .args(["-std=c++20", &format!("-fclang-compat={level}"), lib, "use.cpp", "-o"])
                .arg(&exe)
                .current_dir(&dir)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&o.stderr);
            assert!(o.status.success(), "{lib}, level {level}:\n{err}");
            let o = Command::new(&exe).output().unwrap();
            let out = String::from_utf8_lossy(&o.stdout);
            assert_eq!((o.status.code(), out.trim()), (Some(0), "0"), "{lib}, level {level}");
        };
        std::thread::scope(|s| {
            s.spawn(|| run("22"));
            s.spawn(|| run("19"));
        });
    }
}
