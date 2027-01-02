//! [expr.const], [basic.start.static]. Address expressions in a group
//! of initializers awaiting their fallback folds (WP-7024).
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use kiln_driver::front_end::{FrontEndOptions, run_front_end};

use super::scratch::scratch;

const LEVELS: [&str; 2] = ["-fclang-compat=22", "-fclang-compat=19"];

fn records(n: usize, array: bool, namespace: bool) -> String {
    let mut s = String::new();
    if namespace {
        s.push_str("namespace ns {\n");
    }
    s.push_str("const double d = 1;\nstruct N { const N ");
    if array {
        write!(s, "*p[{}]", n - 1).unwrap();
    } else {
        for i in 0..n - 1 {
            if i != 0 {
                s.push_str(", ");
            }
            write!(s, "*p{i}").unwrap();
        }
    }
    s.push_str("; int v; };\n");
    for i in 0..n {
        writeln!(s, "extern const N n{i};").unwrap();
    }
    for i in 0..n {
        write!(s, "const N n{i} = {{").unwrap();
        if array {
            s.push('{');
        }
        for j in 0..n {
            if j != i {
                write!(s, "&n{j}, ").unwrap();
            }
        }
        if array {
            s.push_str("}, ");
        }
        s.push_str("int(d)};\n");
    }
    s.push_str("inline int f() { return 1; }\n");
    if namespace {
        s.push_str("}\n");
    }
    s
}

fn counts(dir: &Path, level: &str, src: &str) -> (u64, u64) {
    let path = dir.join("count.cpp");
    std::fs::write(&path, src).unwrap();
    let args = ["-std=gnu++20", level, "-fsyntax-only", path.to_str().unwrap()].map(String::from);
    let r = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
        (fe.oven.stats().read_inits(), fe.oven.stats().array_thaws())
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
    r.value.unwrap()
}

fn kiln(dir: &Path, level: &str, args: &[&str], ok: bool) -> String {
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(dir)
        .args(["-std=gnu++20", level])
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.success(), ok, "{level} {args:?}: {text}");
    text
}

fn ir(dir: &Path, level: &str, opt: &str, src: &str, extra: &[&str]) -> String {
    std::fs::write(dir.join("use.cpp"), src).unwrap();
    let args = [extra, &[opt, "-S", "-emit-llvm", "use.cpp", "-o", "use.ll"]].concat();
    let log = kiln(dir, level, &args, true);
    if extra.contains(&"-include-pch") {
        assert!(log.contains("snapshot matches; restoring it"), "{log}");
    } else if extra.contains(&"-fkiln-bmi-image") {
        assert!(log.contains("imported 'm' from its declaration image"), "{log}");
    } else {
        assert!(log.is_empty(), "{log}");
    }
    std::fs::read_to_string(dir.join("use.ll")).unwrap()
}

fn check_records(text: &str, n: usize, array: bool, namespace: bool) {
    assert!(!text.contains("llvm.global_ctors"), "{text}");
    let name = |i| if namespace { format!("@_ZN2ns2n{i}E") } else { format!("@n{i}") };
    for i in 0..n {
        let line = text.lines().find(|l| l.starts_with(&format!("{} =", name(i)))).unwrap();
        let fields = (0..n)
            .filter(|&j| j != i)
            .map(|j| format!("ptr {}", name(j)))
            .collect::<Vec<_>>()
            .join(", ");
        let fields = if array { format!("[{} x ptr] [{fields}]", n - 1) } else { fields };
        assert!(
            line.contains("constant ") && line.contains(&format!("{{ {fields}, i32 1 }}")),
            "{line}"
        );
    }
}

fn images(dir: &Path, level: &str) {
    let declarations = records(3, false, true);
    std::fs::write(dir.join("h.h"), &declarations).unwrap();
    kiln(dir, level, &["-x", "c++-header", "h.h", "-o", "h.pch"], true);
    let exports = declarations.replace("const double d", "inline const double d");
    std::fs::write(dir.join("m.cppm"), format!("export module m;\nexport {exports}")).unwrap();
    kiln(dir, level, &["-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"], true);
    let read = "extern const int result = ns::n0.p0->v + ns::n1.p1->v + ns::n2.p0->v;";
    for (prefix, flags) in [
        (&*declarations, &[][..]),
        ("", &["-v", "-include-pch", "h.pch"][..]),
        ("import m;\n", &["-v", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm"][..]),
    ] {
        let text = ir(dir, level, "-O0", &format!("{prefix}{read}"), flags);
        assert!(
            text.lines().any(|l| l.starts_with("@result =") && l.contains("constant i32 3,")),
            "{text}"
        );
    }
}

#[test]
fn direct_addresses_do_not_restart_initializers() {
    let dir = scratch("direct-addresses");
    // Test the event bound at two nodes first. The old evaluator makes
    // four initializer reads there, so it fails before the three-node
    // case can keep restarting initializers. Each larger case pays once
    // for d and once for each node after the first.
    for level in LEVELS {
        for array in [false, true] {
            for n in [2, 3, 4, 8, 64] {
                let src = records(n, array, true) + "int main() { return 0; }\n";
                assert_eq!(counts(&dir, level, &src).0, n as u64, "{level} {n} {array}");
                if n == 3 {
                    for opt in ["-O0", "-O2"] {
                        check_records(&ir(&dir, level, opt, &src, &[]), n, array, true);
                    }
                }
            }
        }
        images(&dir, level);
    }
}

#[test]
fn records_settled_at_the_declaration() {
    let dir = scratch("settled-records");
    for level in LEVELS {
        for n in [2, 3, 4, 8] {
            for opt in ["-O0", "-O2"] {
                let src = records(n, false, false) + "int main() { return 0; }\n";
                check_records(&ir(&dir, level, opt, &src, &[]), n, false, false);
            }
        }
    }
}

#[test]
fn rebind_reloads_the_provisional_table() {
    let dir = scratch("provisional-reload");
    // Taking &d starts a nested initializer with m's binding lifted.
    // Its tab points at m's placeholder. Restoring the binding must
    // invalidate that table before the last member reads the first.
    // Without bind_object's invalidation only three thaws occur.
    let src = r"
namespace ns {
struct M { int x; const double *p; int y; };
extern const M m;
constexpr const M *tab[] = {&m};
const double seed = 7;
inline const double d = (tab[0] == &m ? seed : 0);
constexpr M m = {7, &d, tab[0]->x};
static_assert(m.y == 7);
}
";
    for level in LEVELS {
        assert_eq!(counts(&dir, level, src).1, 4, "{level}");
    }
}

const TWO: &str = "namespace ns {\n\
                   const double d = 1;\n\
                   struct N { const N *a; int v; };\n\
                   extern const N n0, n1;\n";

#[test]
fn read_the_pointed_to_member() {
    let dir = scratch("direct-read");
    let read = format!(
        "{TWO}
const N n0 = {{&n1, int(d) + 6}};
const N n1 = {{&n0, int(d)}};
extern const N n2 = {{&n0, n1.a->v}};
extern const int direct = (*&n0).v;
}}
"
    );
    let dynamic = format!(
        "{TWO}
extern int rt();
const N n0 = {{&n1, rt()}};
const N n1 = {{&n0, int(d)}};
int probe = __builtin_constant_p(n1.a->v);
int rt() {{ return 7; }}
}}
int main() {{ return ns::probe || ns::n1.a->v != 7; }}
"
    );
    for level in LEVELS {
        for opt in ["-O0", "-O2"] {
            let text = ir(&dir, level, opt, &read, &[]);
            assert!(
                text.lines()
                    .any(|l| l.starts_with("@_ZN2ns2n2E =")
                        && l.contains("{ ptr @_ZN2ns2n0E, i32 7 }")),
                "{text}"
            );
            assert!(
                text.lines()
                    .any(|l| l.starts_with("@_ZN2ns6directE =") && l.contains("constant i32 7,")),
                "{text}"
            );
            let text = ir(&dir, level, opt, &dynamic, &[]);
            assert!(
                text.lines()
                    .any(|l| l.starts_with("@_ZN2ns5probeE =") && l.contains("global i32 0,")),
                "{text}"
            );
            if opt == "-O0" {
                assert!(text.contains("call noundef i32 @_ZN2ns2rtEv()"), "{text}");
            }
            kiln(&dir, level, &[opt, "use.cpp", "-o", "run"], true);
            assert!(Command::new(dir.join("run")).status().unwrap().success());
        }
    }
}

#[test]
fn nonconstant_member_diagnostics_in_order() {
    let dir = scratch("direct-errors");
    let src = format!(
        "{TWO}int data = 4;
const N n0 = {{&n1, data}};
const N n1 = {{&n0, int(d)}};
constexpr int a = n1.a->v;
constexpr int b = n0.a->v;
}}
"
    );
    std::fs::write(dir.join("bad.cpp"), src).unwrap();
    for level in LEVELS {
        let log = kiln(&dir, level, &["-fsyntax-only", "bad.cpp"], false);
        let messages: Vec<_> = log.lines().filter_map(|l| l.strip_prefix("bad.cpp:")).collect();
        assert_eq!(
            messages,
            [
                "8:15: error: constexpr variable 'a' must be initialized by a constant expression",
                "8:19: note: read of non-constexpr variable 'n1' is not allowed in a constant expression",
                "7:9: note: declared here",
                "9:15: error: constexpr variable 'b' must be initialized by a constant expression",
                "9:19: note: read of non-constexpr variable 'n0' is not allowed in a constant expression",
                "6:9: note: declared here",
            ],
            "{log}"
        );
    }
}
