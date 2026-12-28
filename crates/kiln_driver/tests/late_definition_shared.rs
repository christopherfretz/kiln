//! WP-5584, known failures at the shared-library boundary. Both units refer
//! to one inline object. If one expects its value in the file and the other
//! runs an initializer, the first may see zero, or the initializer may try
//! to write read-only data. A compile or link failure never counts as a hit.
//!
//! The merged compiler was measured on `AArch64` Linux. The earlier x86-64
//! observations predate this merge and omit some cells, so leave that
//! target unasserted until the same programs have been measured there.
#![cfg(all(target_os = "linux", target_arch = "aarch64"))]
#![forbid(unsafe_code)]

mod scratch;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Command;

const LIST: &str = "namespace std { template <class E> class initializer_list {
    const E *b; decltype(sizeof 0) n;
public:
    constexpr const E *begin() const { return b; }
    constexpr decltype(sizeof 0) size() const { return n; }
}; }";
const ARRAY: &str = "typedef const int T2[2];";
const MEMBER: &str = "struct A { const int &r; };";
const CLASS: &str = "struct P { int n; constexpr P(int x) : n(x) {} };";
const AT: &str = "constexpr int a[2] = {3, 4};
constexpr const int &at(double x) { return a[x / 0.0 > 0]; }";

// Extra declarations, inline definition, expression read by each unit,
// whether the reverse order (clang executable) gives the right output.
// Both optimization levels and both compatibility levels agree on success.
const CASES: &[(&str, &str, &str, bool)] = &[
    ("", "const int m = v + 1; static int q = m + 0;", "m", false),
    (LIST, "const std::initializer_list<int> m = {v + 1, 2, 3};", "*m.begin()", false),
    (LIST, "std::initializer_list<int> m = {v + 1, 2, 3};", "*m.begin()", false),
    (ARRAY, "T2 &m = {v + 1, 2};", "m[0]", false),
    ("", "int &&m = v + 1;", "m", true),
    (MEMBER, "A m = {v + 1};", "m.r", true),
    (CLASS, "const P &m = P(v + 1);", "m.n", true),
    (CLASS, "const int &m = P(v + 1).n;", "m", true),
    (CLASS, "const P &m = {v + 1};", "m.n", false),
    ("struct A { const int &r; int s; };", "A m = {5, v + 1};", "m.r", true),
    ("struct A { const int &r; const int &s; };", "A m = {5, v + 1};", "m.r", true),
    ("", "const int &m = at(1) + 1;", "m", true),
    ("", "const double &m = at(1) + 1;", "(int)m", false),
    (MEMBER, "A m = {at(1) + 1};", "m.r", true),
    (MEMBER, "const A m = {at(1) + 1};", "m.r", true),
    ("", "int &&m = at(1) + 1;", "m", true),
    (CLASS, "const P &m = P(at(1) + 1);", "m.n", true),
    (ARRAY, "T2 &m = {at(1) + 1, 2};", "m[0]", false),
    (MEMBER, "const A &m = {at(1) + 1};", "m.r", false),
];

fn sources(dir: &Path, n: usize, namespace: bool) {
    let (extra, def, read, _) = CASES[n - 1];
    let at = if n >= 12 { AT } else { "" };
    let (open, close) =
        if namespace { ("namespace N {", "} using namespace N;") } else { ("", "") };
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    write(
        "h.h",
        &format!(
            "{at}\n{extra}\n{open}
namespace {{ extern const int v; }}
inline {def}
namespace {{ extern const int v = 4; }}
{close}\n"
        ),
    );
    if n == 1 {
        write(
            "main.cpp",
            "#include \"h.h\"\nextern \"C\" int printf(const char*,...); int two();
int main(){ printf(\"exe %d%d lib %d\\n\", q, m, two()); }",
        );
        write("two.cpp", "#include \"h.h\"\nint two(){ return q*10+m; }");
    } else {
        for unit in ["one", "two"] {
            write(
                &format!("{unit}.cpp"),
                &format!("#include \"h.h\"\nint {unit}0() {{ return {read}; }}"),
            );
        }
        write(
            "main.cpp",
            "extern \"C\" int printf(const char*, ...); int one0(); int two0();
int main() { int a = one0(); int b = two0(); printf(\"%d %d\", a, b); }",
        );
    }
}

#[test]
fn mixed_inline_initialization_known_failures() {
    let dir = scratch::scratch("late-shared");
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    for level in [22, 19] {
        let clang = format!("clang++-{level}");
        if Command::new(&clang).arg("--version").output().is_err() {
            eprintln!("skipping mixed links without {clang}");
            continue;
        }
        let build = |use_kiln: bool, args: &[&str]| {
            let mut c = Command::new(if use_kiln { kiln.as_path() } else { Path::new(&clang) });
            if use_kiln {
                c.arg(format!("-fclang-compat={level}"));
            }
            let o = c.current_dir(&dir).args(args).output().unwrap();
            assert!(o.status.success(), "{c:?}: {}", String::from_utf8_lossy(&o.stderr));
        };
        for (i, &(_, def, _, reverse_ok)) in CASES.iter().enumerate() {
            let n = i + 1;
            let want = if n == 1 { "exe 55 lib 55" } else { "5 5" };
            for namespace in [false, true] {
                if (n == 1 && namespace) || ((7..=9).contains(&n) && !namespace) {
                    continue;
                }
                sources(&dir, n, namespace);
                if n != 1 {
                    build(false, &["-c", "main.cpp", "-o", "main.o"]);
                }
                for opt in ["-O0", "-O2"] {
                    for kiln_exe in [true, false] {
                        build(
                            !kiln_exe,
                            &["-std=c++20", "-w", opt, "-fPIC", "-c", "two.cpp", "-o", "two.o"],
                        );
                        build(false, &["-shared", "two.o", "-o", "libt.so"]);
                        let mut link = vec!["main.o", "./libt.so", "-o", "x"];
                        if n == 1 {
                            build(
                                kiln_exe,
                                &["-std=c++20", "-w", opt, "-c", "main.cpp", "-o", "main.o"],
                            );
                        } else {
                            build(
                                kiln_exe,
                                &["-std=c++20", "-w", opt, "-fPIC", "-c", "one.cpp", "-o", "one.o"],
                            );
                            link.insert(1, "one.o");
                        }
                        build(false, &link);
                        let out = Command::new(dir.join("x")).current_dir(&dir).output().unwrap();
                        let got = String::from_utf8_lossy(&out.stdout);
                        // Loader errors (e.g. a missing library) and unrelated
                        // signals are not evidence of the known failure.
                        assert!(
                            out.status.success() || out.status.signal() == Some(11),
                            "{n} {def} {level} {opt} kiln_exe={kiln_exe}: {out:?}"
                        );
                        let right = out.status.success() && got.trim() == want;
                        assert_eq!(
                            right,
                            !kiln_exe && reverse_ok,
                            "{n} {def} namespace={namespace} level={level} {opt} kiln_exe={kiln_exe}: {} {got}",
                            out.status
                        );
                    }
                }
            }
        }
    }
}
