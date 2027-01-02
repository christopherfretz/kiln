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
