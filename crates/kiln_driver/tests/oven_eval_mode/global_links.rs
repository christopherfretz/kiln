//! [expr.const], [basic.start.static]. A frozen list of pointers names
//! objects whose initializers in turn name the lists (WP-7016).
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use super::{Budget, ClientBridge, Oven, Std, fn_return_expr, scalar_int, with_sema};

fn graph(n: usize) -> String {
    // Keep the definitions in one namespace block. The int(d) conversions
    // fold outside constant evaluation, when the block ends.
    let mut src = String::from(
        "namespace n { const double d = 1; struct S { const S *const *links; int n; };\n",
    );
    for i in 0..n {
        writeln!(src, "extern const S node{i};").unwrap();
    }
    for i in 0..n {
        write!(src, "static const S *const links{i}[] = {{").unwrap();
        for j in 0..n {
            if i != j {
                write!(src, "&node{j}, ").unwrap();
            }
        }
        src.push_str("nullptr};\n");
    }
    for i in 0..n {
        writeln!(src, "extern const S node{i} = {{links{i}, int(d)}};").unwrap();
    }
    src.push_str("}\n");
    src
}

fn ir(src: &str, level: &str) -> String {
    let dir = super::scratch::scratch("global-links");
    std::fs::write(dir.join("links.cpp"), src).unwrap();
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(&dir)
        .args(["-std=gnu++23", level, "-O0", "-S", "-emit-llvm", "links.cpp", "-o", "links.ll"])
        .output()
        .unwrap();
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(dir.join("links.ll")).unwrap()
}

fn check_node(text: &str, i: usize, dynamic: bool) {
    let name = format!("@_ZN1n5node{i}E =");
    let line = text.lines().find(|l| l.starts_with(&name)).unwrap();
    if dynamic {
        assert!(line.contains("global") && line.contains("zeroinitializer"), "{line}");
        assert!(
            text.contains(&format!("store ptr @_ZN1nL6links{i}E, ptr @_ZN1n5node{i}E")),
            "{text}"
        );
    } else {
        assert!(
            line.contains("constant")
                && line.contains(&format!("{{ ptr @_ZN1nL6links{i}E, i32 1 }}")),
            "{line}"
        );
    }
}

#[test]
fn mutually_referencing_lists() {
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for n in [3, 5] {
            let text = ir(&graph(n), level);
            assert!(!text.contains("llvm.global_ctors"), "{text}");
            for i in 0..n {
                check_node(&text, i, false);
                let mut expected = format!("[{n} x ptr] [");
                for j in 0..n {
                    if j != i {
                        write!(expected, "ptr @_ZN1n5node{j}E, ").unwrap();
                    }
                }
                expected.push_str("ptr null]");
                assert!(text.contains(&expected), "{text}");
            }
        }
    }
}

#[test]
fn read_through_list_during_initialization() {
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for read in [false, true] {
            for dynamic in [false, true] {
                let mut src = graph(3);
                if read {
                    src = src.replace("links2, int(d)", "links2, links2[0]->n");
                }
                if dynamic {
                    src = src
                        .replace("const double d", "double x = 2; const double d")
                        .replace("links0, int(d)", "links0, int(x)");
                }
                let text = ir(&src, level);
                check_node(&text, 0, dynamic);
                check_node(&text, 1, false);
                check_node(&text, 2, read && dynamic);
                assert_eq!(
                    text.matches("call void @__cxx_global_var_init").count(),
                    usize::from(dynamic) + usize::from(read && dynamic)
                );
            }
        }
        let text = ir(
            "struct S { const S *next; }; extern const S a; const S b = {&a}; const S a = {&b}; const S *f() { return b.next->next; }",
            level,
        );
        assert!(text.contains("@_ZL1b = internal constant %struct.S { ptr @a }"), "{text}");
        assert!(text.contains("constant %struct.S { ptr @_ZL1b }"), "{text}");
    }
}

/// The inline definitions await use. Read each node from another node's
/// list in a fresh Oven, twice in the same expression. The first read
/// needs the shared double and one node. Each later pair of reads needs
/// exactly one more initializer, however many addresses its list holds.
#[test]
fn one_read_per_node() {
    for n in [8, 64] {
        let mut src = graph(n).replace("extern const S node", "extern inline const S node");
        // Measure the declarations alone. Checking a return expression
        // can itself try to fold its operands during parsing.
        with_sema(&src, Std::Cxx23, |sema| {
            assert_eq!(sema.oven().stats().read_inits(), 1);
        });
        for i in 0..n {
            let list = (i + 1) % n;
            let at = if i < list { i } else { i - 1 };
            let field = format!("n::links{list}[{at}]->n");
            writeln!(src, "int read{i}() {{return {field} + {field};}}").unwrap();
        }
        with_sema(&src, Std::Cxx23, |sema| {
            let mut oven = Oven::new(Budget::default());
            let mut b = ClientBridge { ast: &mut sema.ast };
            for i in 0..n {
                let e = fn_return_expr(b.ast, &format!("read{i}"));
                let value = oven.fold_rvalue(&mut b, e).and_then(|v| scalar_int(&b.ast.consts, v));
                assert_eq!(value, Some(2));
                assert_eq!(oven.stats().read_inits(), i as u64 + 2, "node {i} of {n}");
            }
        });
    }
}

#[test]
fn non_constant_tail_diagnostics_in_order() {
    let src = "struct S { const S *next; int n; };\n\
               int d = 1;\n\
               const S last = {nullptr, d};\n\
               constexpr S mid = {&last, 2};\n\
               constexpr S first = {&mid, 3};\n\
               constexpr int x = first.next->next->n;\n\
               constexpr int y = mid.next->n;\n";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let dir = super::scratch::scratch("global-links-error");
        std::fs::write(dir.join("links.cpp"), src).unwrap();
        let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .current_dir(&dir)
            .args(["-std=gnu++23", level, "-fsyntax-only", "links.cpp"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let stderr = String::from_utf8(out.stderr).unwrap();
        let messages: Vec<_> =
            stderr.lines().filter_map(|l| l.split_once("links.cpp:").map(|(_, m)| m)).collect();
        assert_eq!(
            messages,
            [
                "6:15: error: constexpr variable 'x' must be initialized by a constant expression",
                "6:19: note: read of non-constexpr variable 'last' is not allowed in a constant expression",
                "3:9: note: declared here",
                "7:15: error: constexpr variable 'y' must be initialized by a constant expression",
                "7:19: note: read of non-constexpr variable 'last' is not allowed in a constant expression",
                "3:9: note: declared here",
            ],
            "{stderr}"
        );
    }
}

/// [expr.const], [expr.add]. Preserve the identity, offsets and
/// past-the-end mark when the pointer comes from a copy of a frozen list.
#[test]
fn frozen_member_and_past_the_end() {
    let src = r"
struct Node { const Node *next; int payload; };
extern const Node a, b, c;
constexpr Node a = {&b, 10};
constexpr Node b = {&c, 20};
constexpr Node c = {&a, 30};
static_assert(a.next == &b && b.next == &c && c.next == &a);
static_assert(a.next->next->next->payload == 10);
constexpr Node copy = a;
static_assert(copy.next->payload == 20);
constexpr const int *offsets[] = {&c.payload, &a.payload};
static_assert(*offsets[0] == 30 && *offsets[1] == 10);
constexpr const Node *ends[] = {&b+1, &a+1};
static_assert(ends[0][-1].payload == 20);
constexpr bool check() {
  Node local = a;
  return local.next == &b && local.next->next == &c;
}
static_assert(check());
static_assert(__builtin_constant_p(copy.next->payload));
";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        ir(src, level);
    }
}

/// A speculative evaluation can put a stored value in a different slot
/// from its reserved address. Both loads must find the same object.
#[test]
fn repeated_load_in_a_trial() {
    let src = r"
struct S { const S *next; int n; };
extern const S a, b;
constexpr S a = {&b, 1}, b = {&a, 2};
constexpr const S *links[] = {&a, &b};
static_assert(__builtin_constant_p(links[0]->n + links[0]->n));
static_assert(__builtin_constant_p(links[1]->next->n + links[1]->next->n));
static_assert(links[0]->next == &b);
static_assert(links[1]->next->n == 1);
";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        ir(src, level);
    }
}

/// Each static assertion is a separate evaluation. The pointer table is
/// the only array. Resolving one element must leave the table available
/// to all subsequent evaluations, even with the other nodes unresolved.
#[test]
fn one_thaw_for_many_reads() {
    use kiln_driver::front_end::{FrontEndOptions, run_front_end};
    let dir = super::scratch::scratch("one-thaw");
    for n in [8, 64] {
        let mut src =
            String::from("struct N { const N *next; int v; }; constexpr N leaf{nullptr, -1};\n");
        for i in 0..n {
            writeln!(src, "extern const N n{i};").unwrap();
        }
        src.push_str("constexpr const N *tab[] = {");
        for i in 0..n {
            write!(src, "&n{i},").unwrap();
        }
        src.push_str("};\n");
        for i in 0..n {
            writeln!(src, "constexpr N n{i}{{&leaf, {i}}};").unwrap();
        }
        let reads = "static_assert(tab[0]->v == 0);\n".repeat(n);
        let m = dir.join("m.cppm");
        let pcm = dir.join("m.pcm");
        std::fs::write(&m, format!("export module m;\nexport {{\n{src}}}\n")).unwrap();
        let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
            .args(["-std=gnu++23", "--precompile"])
            .arg(&m)
            .arg("-o")
            .arg(&pcm)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        for import in [false, true] {
            let file = dir.join("use.cpp");
            let mut args = vec!["-std=gnu++23".to_owned(), "-fsyntax-only".to_owned()];
            let decls = if import {
                args.push(format!("-fmodule-file=m={}", pcm.display()));
                "import m;\n"
            } else {
                &src
            };
            std::fs::write(&file, format!("{decls}{reads}")).unwrap();
            args.push(file.display().to_string());
            let r = run_front_end("kiln++", &args, FrontEndOptions::default(), |fe| {
                fe.oven.stats().array_thaws()
            })
            .unwrap();
            assert_eq!(r.errors, 0, "{:?}", r.first_error);
            assert_eq!(r.value, Some(1), "n={n}, import={import}");
        }
    }
}

fn run_values(src: &str, level: &str, opt: &str, want: &str) {
    let dir = super::scratch::scratch("links-values");
    std::fs::write(dir.join("links.cpp"), src).unwrap();
    let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .current_dir(&dir)
        .args(["-std=gnu++23", level, opt, "links.cpp", "-o", "run"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let r = Command::new(dir.join("run")).output().unwrap();
    assert!(r.status.success(), "{level} {opt}: {r:?}");
    assert_eq!(String::from_utf8(r.stdout).unwrap().trim(), want, "{level} {opt}");
}

/// [basic.life], [basic.start.static]. At both levels and optimization
/// settings main printed 1 1011. The table now designates the object
/// under construction for the self comparison, and the initialized
/// sibling for the read. The program prints 111 111011.
#[test]
fn inline_objects_read_their_addresses_and_siblings() {
    let src = r#"
const double d = 1;
struct S { const S *const *tab; int v; };
namespace n {
inline extern const S a, b;
static constexpr const S *tab[] = {&a, &b};
inline const S a = {tab, int(d) + (tab[0] == &a) * 10 + (tab[1] == &b) * 100};
inline const S b = {tab, int(d) + (tab[1] == &b) * 10 + tab[0]->v * 1000};
}
int f() { return n::a.v; }
int g() { return n::b.v; }
extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", f(), g()); }
"#;
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for opt in ["-O0", "-O2"] {
            run_values(src, level, opt, "111 111011");
        }
    }
}

/// With both compatibility levels main printed 2 2 2 at -O0 and 2 2 102
/// at -O2. Both now print 2 2 102. The hundreds digit records the builtin
/// answer, and the rest must equal x0.v when the builtin answers one.
/// With `rt()`, both builds print 7 2 0: x2 sees the zero-initialized x0
/// before its dynamic initialization and the builtin answers zero.
#[test]
fn constant_probe_of_a_later_initializer() {
    let src = r#"
struct S { const S *next; int v; };
extern const S x0, x1, x2;
constexpr const S *tab[] = {&x0, &x1, &x2};
const S x2 = {nullptr, __builtin_constant_p(tab[0]->v) * 100 + tab[0]->v};
const S x1 = {&x0, 2};
const S x0 = {nullptr, tab[1]->v};
extern "C" int printf(const char *, ...);
int main() { printf("%d %d %d\n", x0.v, x1.v, x2.v); }
"#;
    let dynamic = src.replace(
        "const S x0 = {nullptr, tab[1]->v};",
        "extern int rt(); const S x0 = {nullptr, rt()}; int rt() { return 7; }",
    );
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for opt in ["-O0", "-O2"] {
            run_values(src, level, opt, "2 2 102");
            run_values(&dynamic, level, opt, "7 2 0");
        }
    }
}

/// A further use of the sibling's payload. Both main and the first
/// implementation loaded k. The return now folds at -O0.
#[test]
fn inline_constant_from_the_second_node() {
    let src = r"
inline const double d = 1;
struct S { const S *const *tab; int v; };
namespace n {
inline extern const S a, b;
static constexpr const S *tab[] = {&a, &b};
inline const S a = {tab, int(d) + (tab[0] == &a) * 10 + (tab[1] == &b) * 100};
inline const S b = {tab, int(d) + (tab[1] == &b) * 10 + tab[0]->v * 1000};
inline const int k = tab[1]->v;
}
int f() { return n::k; }
";
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let text = ir(src, level);
        let body = text.split_once("@_Z1fv(").unwrap().1.split_once('}').unwrap().0;
        assert!(body.contains("ret i32 111011"), "{body}");
    }
}

/// A scalar-returning function can observe a bound object by loading a
/// pointer, without taking a pointer argument or returning one.
#[test]
fn bound_table_load_does_not_memoize_the_call() {
    let src = r"
struct S { const S *next; bool present; };
extern const S a;
constexpr const S *tab[] = {&a, nullptr};
constexpr bool present(int i) { return tab[i] != nullptr; }
constexpr S a = {nullptr, present(0)};
bool warm() { return tab[1] == nullptr; }
bool after() { return present(0); }
";
    with_sema(src, Std::Cxx23, |sema| {
        let mut oven = Oven::new(Budget::default());
        let mut b = ClientBridge { ast: &mut sema.ast };
        let (a, init) = super::global_var(b.ast, "a");
        let warm = fn_return_expr(b.ast, "warm");
        let after = fn_return_expr(b.ast, "after");
        // Thaw the table while the first entry is still a reservation.
        let v = oven.fold_manifest(&mut b, warm).unwrap();
        assert_eq!(scalar_int(&b.ast.consts, v), Some(1));
        assert_eq!(oven.memo_len(), 0);
        oven.fold_constant_init(&mut b, init, a).unwrap();
        assert_eq!(oven.memo_len(), 0, "present(0) observed a under construction");
        let v = oven.fold_manifest(&mut b, after).unwrap();
        assert_eq!(scalar_int(&b.ast.consts, v), Some(1));
        assert_eq!(oven.memo_len(), 1, "the same call after construction");
    });
}

/// Found in review. At levels 22 and 19 with -O0 and -O2, the compiler
/// before WP-7016 emitted a null h without a dynamic initializer and
/// printed -1. The stored address now names x1 and the program prints 2.
#[test]
fn pointer_initialized_through_an_earlier_table_read() {
    let src = r#"
const double d = 1;
struct S { const S *next; int v; };
namespace n {
extern const S x0, x1;
constexpr const S *tab[] = {&x0, &x1};
static_assert(tab[0] != nullptr);
const S x0 = {tab[1], (int)d};
const S x1 = {tab[0], (int)d + 1};
const S *h = tab[0]->next;
}
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", n::h ? n::h->v : -1); }
"#;
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for opt in ["-O0", "-O2"] {
            run_values(src, level, opt, "2");
        }
    }
}

/// Found in review. At levels 22 and 19 with -O0 and -O2, g1 changed
/// from 1 to 101 when x0 reads x1 through the table. With a literal 5
/// both builds printed 101, and with `rt()` both printed 1. A second
/// probe reports the selected value, or -1 when `__builtin_constant_p(sel(0))` answers 0.
#[test]
fn constant_probe_of_a_copy_from_the_table() {
    let src = r#"
struct S { const S *next; int v; };
extern "C" int printf(const char *, ...);
extern const S x0, x1;
constexpr const S *tab[] = {&x0, &x1};
constexpr int sel(int i) { S c = *tab[i]; return c.v; }
int g1 = (tab[1]->next == nullptr) + __builtin_constant_p(sel(0)) * 100;
const S x1 = {nullptr, 7};
const S x0 = {&x1, tab[1]->v};
int selected = __builtin_constant_p(sel(0)) ? sel(0) : -1;
int main() {
    const S *volatile actual = &x0;
    printf("%d %d %d\n", g1, selected, actual->v);
}
"#;
    let literal = src.replace("tab[1]->v", "5");
    let dynamic = src.replace(
        "const S x0 = {&x1, tab[1]->v};",
        "extern int rt(); const S x0 = {&x1, rt()}; int rt() { return 9; }",
    );
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for opt in ["-O0", "-O2"] {
            run_values(src, level, opt, "101 7 7");
            run_values(&literal, level, opt, "101 5 5");
            run_values(&dynamic, level, opt, "1 -1 9");
        }
    }
}
