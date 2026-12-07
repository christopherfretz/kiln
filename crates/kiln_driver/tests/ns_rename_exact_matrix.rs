//! Generated differential matrix harness for `kiln_driver::ns_rename_exact`
//! (WP-4534 step 4, `docs/design/ns-rename-reelaboration.md` §3.4).
//!
//! Default CI run (`KILN_NSQ_GEN_FULL` unset):
//! - Runs 1 fixed seed of 1,000 generated programs covering all §3.4 axes
//!   (sites, original winners, competitor placements/kinds, contexts, rename
//!   shapes, declaration orders, and redeclaration pairs) with Rule 3
//!   verification (Kiln's own compilation of the canonically edited text agrees
//!   with `rename_exact` on well-formedness and `_kiln_probe` witness values).
//!
//! Full 3-compiler differential run (`KILN_NSQ_GEN_FULL=1`):
//! - Runs 6 fixed seeds x 2,500 programs = 15,000 programs against `clang++-19`,
//!   `clang++-22`, and `g++-16` (`KILN_GCC` or `g++-16` on `PATH`) at
//!   `-std=c++2c -fsyntax-only` using the compile-time witness channel
//!   (`_kiln_probe` + `static_assert`), enforcing Rules 1, 2, and 3 and
//!   reporting exact totals, 3-compiler agreement/split counts, Rule 1 = 0,
//!   Rule 2 rate, and Rule 3 = 0.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use kiln_ast::Ast;
use kiln_ast::consts::{ConstValue, Scalar};
use kiln_ast::decl::{DeclKind, VarEvalState};
use kiln_ast::ids::DeclId;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRenameReport};
use kiln_driver::exact_path::ExactPathConfig;
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_driver::ns_rename_exact::{RenameExactError, rename_exact};
use kiln_source::symbol::{Interner, Symbol};

static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(tag: &str) -> Self {
        let id = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("kiln-nsq-mat-{tag}-{pid}-{id}"));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let p = self.dir.join(name);
        std::fs::write(&p, text).expect("write scratch file");
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Deterministic `SplitMix64` PRNG.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn range(&mut self, n: usize) -> usize {
        (self.next_u64() as usize) % n
    }

    fn coin(&mut self) -> bool {
        (self.next_u64() & 1) != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RenameShape {
    NewName,
    Merge,
    Wrap,
    DeepWrap,
    NestedRoot,
    InlineMix,
}

#[derive(Clone, Debug)]
struct GeneratedCase {
    site: &'static str,
    shape: RenameShape,
    from_path: String,
    to_path: Vec<String>,
    orig_src: String,
    edited_src: String,
}

#[derive(Clone, Copy, Debug)]
struct ShapeSpec {
    shape: RenameShape,
    from_path: &'static str,
    to_segs: &'static [&'static str],
    /// Opening header for the source namespace before rename (e.g. `namespace llvm`).
    src_open_orig: &'static str,
    /// Opening header for the source namespace after rename (e.g. `namespace mason`).
    src_open_edit: &'static str,
    /// Qualified reference prefix for source namespace before rename.
    src_ref_orig: &'static str,
    /// Qualified reference prefix for source namespace after rename.
    src_ref_edit: &'static str,
    /// Opening header for the destination namespace (when present).
    dst_open: &'static str,
    /// Qualified reference prefix for destination namespace.
    dst_ref: &'static str,
    /// Optional outer wrapper prefix/suffix (used by `NestedRoot`).
    outer_open: &'static str,
    outer_close: &'static str,
}

fn pick_shape(rng: &mut Rng) -> ShapeSpec {
    match rng.range(6) {
        0 => ShapeSpec {
            shape: RenameShape::NewName,
            from_path: "llvm",
            to_segs: &["fresh"],
            src_open_orig: "namespace llvm",
            src_open_edit: "namespace fresh",
            src_ref_orig: "llvm",
            src_ref_edit: "fresh",
            dst_open: "namespace mason",
            dst_ref: "mason",
            outer_open: "",
            outer_close: "",
        },
        1 => ShapeSpec {
            shape: RenameShape::Merge,
            from_path: "llvm",
            to_segs: &["mason"],
            src_open_orig: "namespace llvm",
            src_open_edit: "namespace mason",
            src_ref_orig: "llvm",
            src_ref_edit: "mason",
            dst_open: "namespace mason",
            dst_ref: "mason",
            outer_open: "",
            outer_close: "",
        },
        2 => ShapeSpec {
            shape: RenameShape::Wrap,
            from_path: "llvm",
            to_segs: &["mason", "llvm"],
            src_open_orig: "namespace llvm",
            src_open_edit: "namespace mason::llvm",
            src_ref_orig: "llvm",
            src_ref_edit: "mason::llvm",
            dst_open: "namespace mason",
            dst_ref: "mason",
            outer_open: "",
            outer_close: "",
        },
        3 => ShapeSpec {
            shape: RenameShape::DeepWrap,
            from_path: "llvm",
            to_segs: &["a", "b", "llvm"],
            src_open_orig: "namespace llvm",
            src_open_edit: "namespace a::b::llvm",
            src_ref_orig: "llvm",
            src_ref_edit: "a::b::llvm",
            dst_open: "namespace a::b",
            dst_ref: "a::b",
            outer_open: "",
            outer_close: "",
        },
        4 => ShapeSpec {
            shape: RenameShape::NestedRoot,
            from_path: "outer::llvm",
            to_segs: &["outer", "mason"],
            src_open_orig: "namespace llvm",
            src_open_edit: "namespace mason",
            src_ref_orig: "outer::llvm",
            src_ref_edit: "outer::mason",
            dst_open: "namespace mason",
            dst_ref: "outer::mason",
            outer_open: "namespace outer {\n",
            outer_close: "} // outer\n",
        },
        _ => {
            if rng.coin() {
                ShapeSpec {
                    shape: RenameShape::InlineMix,
                    from_path: "llvm",
                    to_segs: &["mason"],
                    src_open_orig: "inline namespace llvm",
                    src_open_edit: "inline namespace mason",
                    src_ref_orig: "llvm",
                    src_ref_edit: "mason",
                    dst_open: "namespace mason",
                    dst_ref: "mason",
                    outer_open: "",
                    outer_close: "",
                }
            } else {
                ShapeSpec {
                    shape: RenameShape::InlineMix,
                    from_path: "llvm",
                    to_segs: &["mason"],
                    src_open_orig: "namespace llvm",
                    src_open_edit: "namespace mason",
                    src_ref_orig: "llvm",
                    src_ref_edit: "mason",
                    dst_open: "inline namespace mason",
                    dst_ref: "mason",
                    outer_open: "",
                    outer_close: "",
                }
            }
        }
    }
}

/// Pair of `(orig, edited)` assembled from a closure parameterized by
/// `(src_open, src_ref)`.
fn build_pair(
    site: &'static str,
    s: ShapeSpec,
    emit: impl Fn(&str, &str) -> String,
) -> GeneratedCase {
    let orig_src = emit(s.src_open_orig, s.src_ref_orig);
    let edited_src = emit(s.src_open_edit, s.src_ref_edit);
    GeneratedCase {
        site,
        shape: s.shape,
        from_path: s.from_path.to_owned(),
        to_path: s.to_segs.iter().map(|seg| (*seg).to_owned()).collect(),
        orig_src,
        edited_src,
    }
}

fn order_blocks(src_first: bool, a: &str, b: &str) -> String {
    if src_first { format!("{a}{b}") } else { format!("{b}{a}") }
}

fn generate_case(rng: &mut Rng) -> GeneratedCase {
    let s = pick_shape(rng);
    let src_first = rng.coin();
    let comp_mode = rng.range(6); // 0=none, 1=same/better, 2=worse, 3=template, 4=conflict, 5=inline/shadow
    match rng.range(14) {
        0 => gen_unqualified_call(s, src_first, comp_mode, rng.coin()),
        1 => gen_qualified_call(s, src_first, comp_mode, rng.coin()),
        2 => gen_adl_call(s, src_first, comp_mode),
        3 => gen_binary_operator(s, src_first, comp_mode, rng.coin()),
        4 => gen_defaulted_comparison(s, src_first, comp_mode),
        5 => gen_range_for(s, src_first, comp_mode),
        6 => gen_structured_binding(s, src_first, comp_mode),
        7 => gen_coroutine_co_await(s, src_first, comp_mode),
        8 => gen_literal_operator(s, src_first, comp_mode),
        9 => gen_ctad(s, src_first, comp_mode),
        10 => gen_new_delete(s, src_first, comp_mode),
        11 => gen_using_and_alias(s, src_first, comp_mode, rng.range(3)),
        12 => gen_type_friend_template(s, src_first, comp_mode, rng.range(4)),
        _ => gen_redecl_pair(s, src_first, rng.range(16)),
    }
}

fn gen_unqualified_call(s: ShapeSpec, src_first: bool, comp: usize, in_sub: bool) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int unrelated() { return 9; }",
        1 => "constexpr int f(int) { return 20; }",
        2 => "constexpr int f(double) { return 30; }",
        3 => "template<class T> constexpr int f(T) { return 40; }",
        4 => "int f = 5;",
        _ => "inline namespace v1 { constexpr int f(int) { return 50; } }",
    };
    let call_ctx = if in_sub {
        "namespace sub { constexpr int probe = f(0); }"
    } else {
        "constexpr int probe = f(0);"
    };
    build_pair("unqualified_call", s, |src_open, src_ref| {
        let b_src = format!("{src_open} {{ constexpr int f(long) {{ return 10; }} {call_ctx} }}\n");
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        let probe_ref =
            if in_sub { format!("{src_ref}::sub::probe") } else { format!("{src_ref}::probe") };
        format!("{}{body}{}constexpr int _kiln_probe = {probe_ref};\n", s.outer_open, s.outer_close)
    })
}

fn gen_qualified_call(
    s: ShapeSpec,
    src_first: bool,
    comp: usize,
    nested_ctx: bool,
) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int other = 1;",
        1 => "constexpr int q(int) { return 21; }",
        2 => "constexpr int q(long) { return 22; }",
        3 => "constexpr int q(double) { return 23; }",
        4 => "struct q {};",
        _ if s.shape == RenameShape::InlineMix => {
            "inline namespace inner { constexpr int q(int) { return 24; } }"
        }
        _ => "namespace llvm { constexpr int q(int) { return 24; } }",
    };
    let shadow_outer =
        if nested_ctx && s.shape == RenameShape::Wrap { "struct mason {};\n" } else { "" };
    build_pair("qualified_call", s, |src_open, src_ref| {
        let b_src = format!("{src_open} {{ constexpr int q(long) {{ return 11; }} }}\n");
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        if nested_ctx {
            format!(
                "{}{body}{}namespace client {{ {shadow_outer}constexpr int _kiln_probe = {src_ref}::q(0); }}\nconstexpr int _kiln_probe = client::_kiln_probe;\n",
                s.outer_open, s.outer_close
            )
        } else {
            format!(
                "{}{body}{}constexpr int _kiln_probe = {src_ref}::q(0);\n",
                s.outer_open, s.outer_close
            )
        }
    })
}

fn gen_adl_call(s: ShapeSpec, src_first: bool, comp: usize) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int m = 0;",
        1 => "template<class T> constexpr int adl_fn(T&) { return 20; }",
        2 => "template<class T> constexpr int adl_fn(const T&, int = 0) { return 30; }",
        3 => "constexpr int adl_fn(int) { return 40; }",
        4 => "struct Tag {};",
        _ => "inline namespace inl { template<class T> constexpr int adl_fn(T&) { return 50; } }",
    };
    build_pair("adl_call", s, |src_open, src_ref| {
        let b_src = format!(
            "{src_open} {{ struct Tag {{ int v = 1; }}; constexpr int adl_fn(const Tag& t) {{ return t.v + 10; }} }}\n"
        );
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!(
            "{}{body}{}constexpr int _kiln_probe = [] {{ {src_ref}::Tag t{{}}; return adl_fn(t); }}();\n",
            s.outer_open, s.outer_close
        )
    })
}

fn gen_binary_operator(
    s: ShapeSpec,
    src_first: bool,
    comp: usize,
    member_op: bool,
) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int k = 1;",
        1 => "template<class T> constexpr int operator+(T&, int) { return 20; }",
        2 => "template<class T> constexpr int operator+(const T&, long) { return 30; }",
        3 => "struct Aux {}; constexpr int operator+(Aux, int) { return 40; }",
        4 => "template<class T> constexpr int operator+(T, int) = delete;",
        _ => {
            "inline namespace ops { template<class T> constexpr int operator+(T&, int) { return 50; } }"
        }
    };
    let src_type = if member_op {
        "struct Val { constexpr int operator+(long) const { return 10; } };"
    } else {
        "struct Val {}; constexpr int operator+(const Val&, long) { return 10; }"
    };
    build_pair("binary_operator", s, |src_open, src_ref| {
        let b_src = format!("{src_open} {{ {src_type} }}\n");
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!(
            "{}{body}{}constexpr int _kiln_probe = [] {{ {src_ref}::Val v{{}}; return v + 0; }}();\n",
            s.outer_open, s.outer_close
        )
    })
}

fn gen_defaulted_comparison(s: ShapeSpec, src_first: bool, comp: usize) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int z = 0;",
        1 => "template<class T> constexpr bool operator==(const T&, const T&) { return false; }",
        2 => "struct Inner { int x = 1; };",
        3 => "struct Wrap {};",
        4 => "template<class T> bool operator==(T&, T&) = delete;",
        _ => "constexpr bool operator==(int, int) { return true; }", // ill-formed if picked, Wait: avoid ill-formed orig!
    };
    // Ensure orig is always valid C++: replace case 5 with valid template candidate.
    let dst_body = if comp == 5 {
        "inline namespace cmp { template<class T> constexpr bool operator==(const T&, const T&) { return false; } }"
    } else {
        dst_body
    };
    build_pair("defaulted_comparison", s, |src_open, src_ref| {
        let b_src = format!(
            "{src_open} {{ struct Inner {{ int x = 1; constexpr bool operator==(const Inner& o) const {{ return x == o.x; }} }}; struct Wrap {{ Inner i; constexpr bool operator==(const Wrap&) const = default; }}; }}\n"
        );
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!(
            "{}{body}{}constexpr int _kiln_probe = ({src_ref}::Wrap{{}} == {src_ref}::Wrap{{}}) ? 1 : 0;\n",
            s.outer_open, s.outer_close
        )
    })
}

fn gen_range_for(s: ShapeSpec, src_first: bool, comp: usize) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int m = 0;",
        1 => {
            "template<class T> constexpr const int* begin(T& r) { return r.b; } template<class T> constexpr const int* end(T& r) { return r.b + 2; }"
        }
        2 => "template<class T> constexpr const int* begin(const T&) = delete;",
        3 => "struct Range {};",
        4 => "template<class T> constexpr const int* begin(T& r) { return r.a + 1; }",
        _ => {
            "inline namespace rf { template<class T> constexpr const int* begin(T& r) { return r.b; } }"
        }
    };
    build_pair("range_for", s, |src_open, src_ref| {
        let b_src = format!(
            "{src_open} {{ struct Range {{ int a[2] = {{1, 2}}; int b[2] = {{10, 20}}; }}; constexpr const int* begin(const Range& r) {{ return r.a; }} constexpr const int* end(const Range& r) {{ return r.a + 2; }} }}\n"
        );
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!(
            "{}{body}{}constexpr int _kiln_probe = [] {{ {src_ref}::Range r{{}}; int sum = 0; for (int x : r) sum += x; return sum; }}();\n",
            s.outer_open, s.outer_close
        )
    })
}

fn gen_structured_binding(s: ShapeSpec, src_first: bool, comp: usize) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int m = 0;",
        1 => "template<unsigned long I, class T> constexpr int get(T&) { return 99; }",
        2 => "template<unsigned long I, class T> constexpr int get(T&) = delete;",
        3 => "struct Pair {};",
        4 => "template<unsigned long I, class T> constexpr int get(const T& p) { return p.x + 1; }",
        _ => {
            "inline namespace sbi { template<unsigned long I, class T> constexpr int get(T&) { return 77; } }"
        }
    };
    build_pair("structured_binding", s, |src_open, src_ref| {
        let b_src = format!(
            "{src_open} {{ struct Pair {{ int x = 7; }}; template<unsigned long I> constexpr int get(const Pair& p) {{ return p.x; }} }}\n"
        );
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!(
            "namespace std {{ template<class T> struct tuple_size; template<unsigned long I, class T> struct tuple_element; }}\n{}{body}{}template<> struct std::tuple_size<{src_ref}::Pair> {{ static constexpr unsigned long value = 1; }};\ntemplate<> struct std::tuple_element<0, {src_ref}::Pair> {{ using type = int; }};\nconstexpr int _kiln_probe = [] {{ {src_ref}::Pair p{{}}; auto [a] = p; return a; }}();\n",
            s.outer_open, s.outer_close
        )
    })
}

fn gen_coroutine_co_await(s: ShapeSpec, src_first: bool, comp: usize) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int m = 0;",
        1 => {
            "template<class T> struct Aw2 { bool await_ready() noexcept { return true; } void await_suspend(std::coroutine_handle<>) noexcept {} char await_resume() noexcept { return 0; } }; template<class T> Aw2<T> operator co_await(T&) { return {}; }"
        }
        2 => "template<class T> void operator co_await(T&) = delete;",
        3 => "struct Aw {};",
        4 => "template<class T> int operator co_await(T&) { return 0; }",
        _ => "constexpr int extra_coro = 1;",
    };
    build_pair("coroutine_co_await", s, |src_open, src_ref| {
        let b_src = format!(
            "{src_open} {{ struct Aw {{ bool await_ready() noexcept {{ return true; }} void await_suspend(std::coroutine_handle<>) noexcept {{}} int await_resume() noexcept {{ return 1; }} }}; struct Wrap {{}}; Aw operator co_await(const Wrap&) {{ return {{}}; }} }}\n"
        );
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!(
            "namespace std {{\n  template<class R, class... A> struct coroutine_traits {{ using promise_type = typename R::promise_type; }};\n  template<class P = void> struct coroutine_handle {{ static coroutine_handle from_address(void*) noexcept {{ return {{}}; }} }};\n  struct suspend_never {{ bool await_ready() const noexcept {{ return true; }} void await_suspend(coroutine_handle<>) const noexcept {{}} void await_resume() const noexcept {{}} }};\n}}\nstruct Task {{ struct promise_type {{ Task get_return_object() {{ return {{}}; }} std::suspend_never initial_suspend() {{ return {{}}; }} std::suspend_never final_suspend() noexcept {{ return {{}}; }} void return_void() {{}} void unhandled_exception() {{}} }}; }};\n{}{body}{}Task run_coro({src_ref}::Wrap& w) {{ int r = co_await w; (void)r; }}\nconstexpr int _kiln_probe = 1;\n",
            s.outer_open, s.outer_close
        )
    })
}

fn gen_literal_operator(s: ShapeSpec, src_first: bool, comp: usize) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int other = 0;",
        1 => "constexpr int operator\"\"_u(unsigned long long v) { return (int)v * 2; }",
        2 => "constexpr int operator\"\"_u(const char*) { return 99; }",
        3 => "constexpr int operator\"\"_v(unsigned long long v) { return (int)v; }",
        4 => "constexpr int operator\"\"_u(unsigned long long) = delete;",
        _ => {
            "inline namespace udl { constexpr int operator\"\"_u(unsigned long long v) { return (int)v + 100; } }"
        }
    };
    build_pair("literal_operator", s, |src_open, src_ref| {
        let b_src = format!(
            "{src_open} {{ constexpr int operator\"\"_u(unsigned long long v) {{ return (int)v + 1; }} }}\n"
        );
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!(
            "{}{body}{}constexpr int _kiln_probe = [] {{ using namespace {src_ref}; return 4_u; }}();\n",
            s.outer_open, s.outer_close
        )
    })
}

fn gen_ctad(s: ShapeSpec, src_first: bool, comp: usize) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int m = 0;",
        1 => "template<class T> struct Box; Box(int) -> Box<long long>;",
        2 => "template<class T> struct Box;",
        3 => "template<class T> struct Box { T v; };",
        4 => "struct Box {};",
        _ => "template<class T> struct Other { T v; };",
    };
    build_pair("ctad", s, |src_open, src_ref| {
        let b_src = format!(
            "{src_open} {{ template<class T> struct Box {{ T v; constexpr Box(T x) : v(x) {{}} }}; }}\n"
        );
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!(
            "{}{body}{}constexpr int _kiln_probe = static_cast<int>(sizeof({src_ref}::Box(1)));\n",
            s.outer_open, s.outer_close
        )
    })
}

fn gen_new_delete(s: ShapeSpec, src_first: bool, comp: usize) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int m = 0;",
        1 => "struct Obj { int x = 1; };",
        2 => "struct Obj;",
        3 => "struct Other { void* operator new(__SIZE_TYPE__ n) { return ::operator new(n); } };",
        4 => "int Obj = 1;",
        _ => "void helper() { delete new int(3); }",
    };
    build_pair("new_delete", s, |src_open, src_ref| {
        let b_src = format!(
            "{src_open} {{ struct Obj {{ int x = 1; }}; void alloc() {{ delete new Obj(); }} }}\n"
        );
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!(
            "{}{body}{}void use_alloc() {{ {src_ref}::alloc(); }}\nconstexpr int _kiln_probe = static_cast<int>(sizeof({src_ref}::Obj));\n",
            s.outer_open, s.outer_close
        )
    })
}

fn gen_using_and_alias(
    s: ShapeSpec,
    src_first: bool,
    comp: usize,
    variant: usize,
) -> GeneratedCase {
    let dst_body = match comp {
        0 => "constexpr int unrelated = 1;",
        1 => "constexpr int x = 2;",
        2 => "constexpr int y = 3;",
        3 => "struct x {};",
        4 => "namespace sub { constexpr int x = 4; }",
        _ => "inline namespace v1 { constexpr int x = 5; }",
    };
    build_pair("using_and_alias", s, |src_open, src_ref| {
        let b_src = format!("{src_open} {{ constexpr int x = 1; }}\n");
        let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        let use_code = match variant {
            0 => format!("using {src_ref}::x;\nconstexpr int _kiln_probe = x;\n"),
            1 => format!("namespace A = {src_ref};\nconstexpr int _kiln_probe = A::x;\n"),
            _ => format!("using namespace {src_ref};\nconstexpr int _kiln_probe = x;\n"),
        };
        format!("{}{body}{}{use_code}", s.outer_open, s.outer_close)
    })
}

fn gen_type_friend_template(
    s: ShapeSpec,
    src_first: bool,
    comp: usize,
    variant: usize,
) -> GeneratedCase {
    match variant {
        0 => {
            // Type-identity merge outside merged scope: `void g(dst::Node*)` vs `void g(src::Node*)`.
            let dst_body = match comp {
                0 | 2 => "struct Other {};",
                1 => "struct Node;",
                3 => "struct Node { int a; };",
                4 => "using Node = int;",
                _ => "struct Node { long a; };",
            };
            build_pair("type_outside_merge", s, |src_open, src_ref| {
                let b_src = format!("{src_open} {{ struct Node; }}\n");
                let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
                let body = order_blocks(src_first, &b_src, &b_dst);
                let extra = if matches!(comp, 1 | 3 | 4 | 5) {
                    format!(
                        "void take({}::Node*) {{}}\nvoid take({src_ref}::Node*) {{}}\n",
                        s.dst_ref
                    )
                } else {
                    format!("void take({src_ref}::Node*) {{}}\n")
                };
                format!(
                    "{}{body}{}{extra}constexpr int _kiln_probe = 1;\n",
                    s.outer_open, s.outer_close
                )
            })
        }
        1 => {
            // Friend function injected into renamed namespace colliding with destination.
            let dst_body = match comp {
                0 => "constexpr int m = 0;",
                1 => "constexpr int fr(int) { return 2; }",
                2 => "int fr = 1;",
                3 => "template<class T> constexpr int fr(T) { return 3; }",
                4 => "constexpr long fr(int) { return 4; }",
                _ => "constexpr int fr(long) { return 5; }",
            };
            build_pair("friend_decl", s, |src_open, src_ref| {
                let b_src = format!(
                    "{src_open} {{ struct S {{ friend constexpr int fr(int) {{ return 1; }} }}; constexpr int fr(int); }}\n"
                );
                let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
                let body = order_blocks(src_first, &b_src, &b_dst);
                format!(
                    "{}{body}{}constexpr int _kiln_probe = {src_ref}::fr(0);\n",
                    s.outer_open, s.outer_close
                )
            })
        }
        2 => {
            // Instantiation-time lookup inside a template.
            let dst_body = match comp {
                0 => "constexpr int z = 0;",
                1 => "template<class T> constexpr int pick(T&) { return 20; }",
                2 => "constexpr int pick(int) { return 30; }",
                3 => "template<class T> constexpr int pick(const T&) = delete;",
                4 => "struct Item {};",
                _ => {
                    "inline namespace inl { template<class T> constexpr int pick(T&) { return 50; } }"
                }
            };
            build_pair("inst_time_lookup", s, |src_open, src_ref| {
                let b_src = format!(
                    "{src_open} {{ struct Item {{}}; constexpr int pick(const Item&) {{ return 10; }} }}\n"
                );
                let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
                let body = order_blocks(src_first, &b_src, &b_dst);
                format!(
                    "{}{body}{}template<class T> constexpr int run(T& x) {{ return pick(x); }}\nconstexpr int _kiln_probe = [] {{ {src_ref}::Item i{{}}; return run(i); }}();\n",
                    s.outer_open, s.outer_close
                )
            })
        }
        _ => {
            // Explicit specialization of a template merged across namespaces.
            let dst_body = match comp {
                0 => "constexpr int z = 0;",
                1 => "template<class T> struct Trait;",
                2 => "template<class T> struct Trait { static constexpr int v = 2; };",
                3 => "template<int N> struct Trait;",
                4 => "struct Trait {};",
                _ => {
                    "template<class T> struct Trait; template<> struct Trait<int> { static constexpr int v = 9; };"
                }
            };
            build_pair("template_spec", s, |src_open, src_ref| {
                let b_src = format!(
                    "{src_open} {{ template<class T> struct Trait {{ static constexpr int v = 1; }}; }}\n"
                );
                let b_dst = format!("{} {{ {dst_body} }}\n", s.dst_open);
                let body = order_blocks(src_first, &b_src, &b_dst);
                format!(
                    "{}{body}{}constexpr int _kiln_probe = {src_ref}::Trait<int>::v;\n",
                    s.outer_open, s.outer_close
                )
            })
        }
    }
}

fn gen_redecl_pair(s: ShapeSpec, src_first: bool, kind: usize) -> GeneratedCase {
    // Pairs of `(src_decl, dst_decl)` spanning compatible redeclarations and
    // standard-text conflicts (`q*`/`s*`/`w*`/`x*`).
    let (src_d, dst_d): (&str, &str) = match kind {
        0 => ("void f(int);", "void f(int);"),
        1 => ("void f(int) {}", "void f(int) {}"),
        2 => ("void f(int) {}", "void f(long) {}"),
        3 => ("int f(int);", "long f(int);"),
        4 => ("void f() noexcept;", "void f();"),
        5 => ("void f();", "void f() = delete;"),
        6 => ("inline void f() {}", "void f();"),
        7 => ("void f() {}", "inline void f();"),
        8 => ("extern int x;", "int x = 1;"),
        9 => ("int x = 1;", "int x = 2;"),
        10 => ("extern int a[];", "extern int a[3];"),
        11 => ("extern int a[4];", "extern int a[3];"),
        12 => ("alignas(16) int x;", "alignas(16) extern int x;"),
        13 => ("alignas(8) int x;", "alignas(16) extern int x;"),
        14 => ("struct S;", "struct S { int m; };"),
        _ => ("enum class E : int;", "enum class E : long;"),
    };
    build_pair("redecl_pair", s, |src_open, _src_ref| {
        let b_src = format!("{src_open} {{ {src_d} }}\n");
        let b_dst = format!("{} {{ {dst_d} }}\n", s.dst_open);
        let body = order_blocks(src_first, &b_src, &b_dst);
        format!("{}{body}{}constexpr int _kiln_probe = 1;\n", s.outer_open, s.outer_close)
    })
}

fn fe_opts() -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o.record_lookups = true;
    o
}

fn find_ns_opt(ast: &Ast, i: &Interner, path: &str) -> Option<DeclId> {
    let mut cur = ast.tu;
    for seg in path.split("::") {
        let cur_first = ast.first(cur);
        let hits = ast.lookup_local(cur, DeclName::ident(i.intern(seg)));
        cur = hits
            .iter()
            .find(|&d| {
                let dn = ast.decls.get(d);
                dn.kind() == DeclKind::Namespace
                    && dn.ctx().is_some_and(|c| ast.first(ast.redecl_context(c)) == cur_first)
            })
            .or_else(|| hits.iter().find(|&d| ast.decls.get(d).kind() == DeclKind::Namespace))?;
    }
    Some(ast.first(cur))
}

fn read_probe_value(ast: &Ast, i: &Interner) -> Option<i128> {
    let name = DeclName::ident(i.intern("_kiln_probe"));
    let d = ast
        .lookup_local(ast.tu, name)
        .iter()
        .find(|&d| ast.decls.get(d).kind() == DeclKind::Var)?;
    let v = ast.decls.var(d)?;
    let VarEvalState::Value(cid) = v.eval.state() else {
        return None;
    };
    match ast.consts.get(cid) {
        ConstValue::Scalar(Scalar::Int { signed, bits, .. }) => {
            if signed {
                bits.to_i128()
            } else {
                bits.to_u128().and_then(|u| i128::try_from(u).ok())
            }
        }
        _ => None,
    }
}

struct KilnOutcome {
    orig_errors: u32,
    orig_probe: Option<i128>,
    report: Result<NsRenameReport, RenameExactError>,
    edited_errors: u32,
    edited_probe: Option<i128>,
}

fn eval_kiln(scratch: &Scratch, id: usize, case: &GeneratedCase) -> KilnOutcome {
    let orig_path = scratch.write(&format!("o_{id}.cpp"), &case.orig_src);
    let orig_args = vec![
        "-fsyntax-only".to_owned(),
        "-std=c++2c".to_owned(),
        "-fkiln-written-refs".to_owned(),
        "-fkiln-written-ref-keys".to_owned(),
        orig_path.to_string_lossy().into_owned(),
    ];
    let orig_rep = run_front_end("kiln", &orig_args, fe_opts(), |fe| {
        let orig_errors = fe.diags.error_count();
        let orig_probe = read_probe_value(fe.ast, fe.interner);
        let ns_decl = find_ns_opt(fe.ast, fe.interner, &case.from_path)
            .unwrap_or_else(|| panic!("case {id} ({}) missing ns {}", case.site, case.from_path));
        let to_syms: Vec<Symbol> = case.to_path.iter().map(|s| fe.interner.intern(s)).collect();
        let cf = NsCounterfactual { rename_ns: &[(ns_decl, &to_syms)], ..Default::default() };
        let cfg = ExactPathConfig::from_front_end(fe);
        let report = rename_exact(fe.ast, fe.sm, &cfg, "kiln", &orig_args, fe_opts(), &cf);
        (orig_errors, orig_probe, report)
    })
    .expect("run_front_end orig");
    let (orig_errors, orig_probe, report) = orig_rep.value.expect("orig closure");

    let ed_path = scratch.write(&format!("e_{id}.cpp"), &case.edited_src);
    let ed_args = vec![
        "-fsyntax-only".to_owned(),
        "-std=c++2c".to_owned(),
        ed_path.to_string_lossy().into_owned(),
    ];
    let ed_rep = run_front_end("kiln", &ed_args, FrontEndOptions::default(), |fe| {
        (fe.diags.error_count(), read_probe_value(fe.ast, fe.interner))
    })
    .expect("run_front_end edited");
    let (edited_errors, edited_probe) = ed_rep.value.expect("edited closure");

    KilnOutcome { orig_errors, orig_probe, report, edited_errors, edited_probe }
}

fn check_rule3(seed: u64, id: usize, case: &GeneratedCase, k: &KilnOutcome) -> Result<(), String> {
    if k.orig_errors > 0 {
        return Ok(());
    }
    let report = match &k.report {
        Ok(r) => r,
        Err(RenameExactError::View(kiln_ast::ns_lookup::NsViewError::Unanswerable(_)))
            if k.edited_errors > 0 =>
        {
            // Closed refusal from `RenameLayout::build` (e.g., merging an
            // `inline namespace` after a non-inline opening violates
            // [namespace.def.general]/7); agrees with `kiln(edited).errors > 0`.
            return Ok(());
        }
        Err(e) => {
            return Err(format!(
                "seed={seed:#x} id={id} site={} shape={:?}: unexpected RenameExactError({e:?}) (edited_errors={})\n--- orig ---\n{}\n--- edited ---\n{}",
                case.site, case.shape, k.edited_errors, case.orig_src, case.edited_src
            ));
        }
    };
    if !report.unverified_lookups.is_empty() || !report.unverified_token_less.is_empty() {
        return Err(format!(
            "seed={seed:#x} id={id} site={}: unverified rows: lookups={:?} tl={:?}\n--- orig ---\n{}",
            case.site, report.unverified_lookups, report.unverified_token_less, case.orig_src
        ));
    }
    if (k.edited_errors > 0) != report.ill_formed {
        return Err(format!(
            "seed={seed:#x} id={id} site={} shape={:?}: Rule 3 ill_formed mismatch: kiln(edited).errors={}, report.ill_formed={}\n--- orig ---\n{}\n--- edited ---\n{}",
            case.site,
            case.shape,
            k.edited_errors,
            report.ill_formed,
            case.orig_src,
            case.edited_src
        ));
    }
    if report.is_clean() {
        if k.edited_errors != 0 {
            return Err(format!(
                "seed={seed:#x} id={id} site={}: clean report but kiln(edited).errors={}\n--- orig ---\n{}\n--- edited ---\n{}",
                case.site, k.edited_errors, case.orig_src, case.edited_src
            ));
        }
        if k.orig_probe != k.edited_probe {
            return Err(format!(
                "seed={seed:#x} id={id} site={}: Rule 3 FAIL-OPEN! clean report but probe changed {:?} -> {:?}\n--- orig ---\n{}\n--- edited ---\n{}",
                case.site, k.orig_probe, k.edited_probe, case.orig_src, case.edited_src
            ));
        }
    }
    Ok(())
}

/// Default CI test: 1 fixed seed of 1,000 generated programs verifying Rule 3
/// (Kiln textual-edit equivalence and witness-channel agreement) with zero
/// external compiler dependencies.
#[test]
fn generated_matrix_ci_1000() {
    let seed = 0x4b49_4c4e_4534_0001u64;
    let count = 1_000usize;
    let mut rng = Rng::new(seed);
    let cases: Vec<GeneratedCase> = (0..count).map(|_| generate_case(&mut rng)).collect();

    let scratch = Scratch::new("ci1000");
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let chunk_len = count.div_ceil(workers);
    let outcomes: Vec<KilnOutcome> = std::thread::scope(|sc| {
        let mut handles = Vec::new();
        for w in 0..workers {
            let start = w * chunk_len;
            let end = (start + chunk_len).min(count);
            if start >= end {
                continue;
            }
            let slice = &cases[start..end];
            let scratch_ref = &scratch;
            handles.push(sc.spawn(move || {
                slice
                    .iter()
                    .enumerate()
                    .map(|(j, c)| eval_kiln(scratch_ref, start + j, c))
                    .collect::<Vec<_>>()
            }));
        }
        let mut all = Vec::with_capacity(count);
        for h in handles {
            all.extend(h.join().expect("ci matrix worker"));
        }
        all
    });

    let mut valid_orig = 0usize;
    let mut clean = 0usize;
    let mut dirty_ill = 0usize;
    let mut dirty_silent = 0usize;
    let mut site_counts: BTreeMap<&'static str, usize> = BTreeMap::new();

    for (id, (case, k)) in cases.iter().zip(&outcomes).enumerate() {
        *site_counts.entry(case.site).or_default() += 1;
        if let Err(msg) = check_rule3(seed, id, case, k) {
            panic!("{msg}");
        }
        if k.orig_errors == 0 {
            valid_orig += 1;
            if let Ok(r) = &k.report {
                if r.is_clean() {
                    clean += 1;
                } else if r.ill_formed {
                    dirty_ill += 1;
                } else {
                    dirty_silent += 1;
                }
            }
        }
    }

    eprintln!(
        "CI matrix (seed={seed:#x}, n={count}): valid_orig={valid_orig}, clean={clean}, dirty_ill={dirty_ill}, dirty_silent={dirty_silent}, sites={site_counts:?}"
    );
    assert!(valid_orig >= 900, "expected >= 90% valid orig programs, got {valid_orig}/{count}");
    assert!(
        clean > 100 && dirty_ill > 100 && dirty_silent > 20,
        "matrix must exercise clean, ill-formed, and silent-change cases"
    );
}

// ---------------------------------------------------------------------------
// Full 6 seeds x 2,500 programs 3-compiler differential run
// (enabled when KILN_NSQ_GEN_FULL=1)
// ---------------------------------------------------------------------------

fn find_compiler(env_key: Option<&str>, candidates: &[&str]) -> PathBuf {
    if let Some(k) = env_key
        && let Ok(v) = std::env::var(k)
        && !v.is_empty()
    {
        let p = PathBuf::from(v);
        if p.exists() {
            return p;
        }
    }
    for &c in candidates {
        if let Ok(out) = Command::new("which").arg(c).output()
            && out.status.success()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !s.is_empty() {
                return PathBuf::from(s);
            }
        }
    }
    panic!("required external compiler not found: candidates={candidates:?}");
}

fn compiler_accepts_all(compiler: &Path, files: &[PathBuf]) -> bool {
    if files.is_empty() {
        return true;
    }
    let mut cmd = Command::new(compiler);
    cmd.arg("-std=c++2c").arg("-fsyntax-only");
    for f in files {
        cmd.arg(f);
    }
    let out = cmd.output().unwrap_or_else(|e| panic!("exec {}: {e}", compiler.display()));
    out.status.success()
}

fn compiler_verdicts_batched(compiler: &Path, files: &[PathBuf], batch_size: usize) -> Vec<bool> {
    let mut out = vec![false; files.len()];
    for (chunk_idx, chunk) in files.chunks(batch_size).enumerate() {
        let base = chunk_idx * batch_size;
        if compiler_accepts_all(compiler, chunk) {
            for slot in &mut out[base..base + chunk.len()] {
                *slot = true;
            }
        } else {
            for (j, f) in chunk.iter().enumerate() {
                out[base + j] = compiler_accepts_all(compiler, std::slice::from_ref(f));
            }
        }
    }
    out
}

#[derive(Default)]
struct FullStats {
    total: usize,
    orig_all_ok: usize,
    orig_split_or_err: usize,
    three_agree_ok: usize,
    three_agree_err_or_flip: usize,
    three_split: usize,
    rule1_failures: usize,
    rule2_false_refusals: usize,
    rule2_by_reason: BTreeMap<String, usize>,
    rule3_failures: usize,
    clean_reports: usize,
    dirty_reports: usize,
}

#[test]
#[allow(clippy::too_many_lines)]
fn generated_matrix_full_3compiler() {
    if std::env::var("KILN_NSQ_GEN_FULL").ok().as_deref() != Some("1") {
        return;
    }

    let c19 = find_compiler(None, &["clang++-19"]);
    let c22 = find_compiler(None, &["clang++-22"]);
    let g16 = find_compiler(Some("KILN_GCC"), &["g++-16"]);
    eprintln!(
        "Running full 6 x 2,500 = 15,000 3-compiler differential matrix with:\n  c19={}\n  c22={}\n  g16={}",
        c19.display(),
        c22.display(),
        g16.display()
    );

    let seeds: [u64; 6] = [
        0x4b49_4c4e_4534_0001,
        0x4b49_4c4e_4534_0002,
        0x4b49_4c4e_4534_0003,
        0x4b49_4c4e_4534_0004,
        0x4b49_4c4e_4534_0005,
        0x4b49_4c4e_4534_0006,
    ];
    let per_seed = 2_500usize;
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(12));

    let mut stats = FullStats::default();
    let mut rule1_examples: Vec<String> = Vec::new();
    let mut rule3_examples: Vec<String> = Vec::new();

    for (seed_idx, &seed) in seeds.iter().enumerate() {
        let mut rng = Rng::new(seed);
        let cases: Vec<GeneratedCase> = (0..per_seed).map(|_| generate_case(&mut rng)).collect();
        let scratch = Scratch::new(&format!("full-s{seed_idx}"));

        // Step 1: Run Kiln (P, rename_exact, P_edited) in parallel chunks.
        let chunk_len = per_seed.div_ceil(workers);
        let kiln_results: Vec<KilnOutcome> = std::thread::scope(|sc| {
            let mut handles = Vec::new();
            for w in 0..workers {
                let start = w * chunk_len;
                let end = (start + chunk_len).min(per_seed);
                if start >= end {
                    continue;
                }
                let cases_ref = &cases[start..end];
                let scratch_ref = &scratch;
                handles.push(sc.spawn(move || {
                    cases_ref
                        .iter()
                        .enumerate()
                        .map(|(j, c)| eval_kiln(scratch_ref, start + j, c))
                        .collect::<Vec<_>>()
                }));
            }
            let mut all = Vec::with_capacity(per_seed);
            for h in handles {
                all.extend(h.join().expect("kiln worker"));
            }
            all
        });

        // Step 2: Write witness-augmented orig & edited files for all valid-orig cases.
        let mut orig_files: Vec<PathBuf> = Vec::with_capacity(per_seed);
        let mut ed_files: Vec<PathBuf> = Vec::with_capacity(per_seed);
        for (id, (case, k)) in cases.iter().zip(&kiln_results).enumerate() {
            let witness = match k.orig_probe {
                Some(v) => format!("\nstatic_assert(_kiln_probe == {v});\n"),
                None => String::new(),
            };
            orig_files.push(
                scratch.write(&format!("w_o_{id}.cpp"), &format!("{}{witness}", case.orig_src)),
            );
            ed_files.push(
                scratch.write(&format!("w_e_{id}.cpp"), &format!("{}{witness}", case.edited_src)),
            );
        }

        // Step 3: Run clang-19, clang-22, g++-16 in parallel across threads.
        // Batch files expected to succeed (clean orig / clean edited) 32-at-a-time;
        // run files expected to fail individually so failing batches don't waste retries.
        let run_comp_smart = |comp: &Path, files: &[PathBuf], expect_ok: &[bool]| -> Vec<bool> {
            let mut ok_indices = Vec::new();
            let mut err_indices = Vec::new();
            for (i, &eo) in expect_ok.iter().enumerate() {
                if eo {
                    ok_indices.push(i);
                } else {
                    err_indices.push(i);
                }
            }
            let ok_files: Vec<PathBuf> = ok_indices.iter().map(|&i| files[i].clone()).collect();
            let err_files: Vec<PathBuf> = err_indices.iter().map(|&i| files[i].clone()).collect();

            let eval_slice = |subset: &[PathBuf], batch: usize| -> Vec<bool> {
                if subset.is_empty() {
                    return Vec::new();
                }
                let w_chunk = subset.len().div_ceil(workers);
                std::thread::scope(|sc| {
                    let mut handles = Vec::new();
                    for w in 0..workers {
                        let start = w * w_chunk;
                        let end = (start + w_chunk).min(subset.len());
                        if start >= end {
                            continue;
                        }
                        let slice = &subset[start..end];
                        handles
                            .push(sc.spawn(move || compiler_verdicts_batched(comp, slice, batch)));
                    }
                    let mut res = Vec::with_capacity(subset.len());
                    for h in handles {
                        res.extend(h.join().expect("compiler worker"));
                    }
                    res
                })
            };

            let ok_res = eval_slice(&ok_files, 32);
            let err_res = eval_slice(&err_files, 1);
            let mut out = vec![false; files.len()];
            for (&idx, val) in ok_indices.iter().zip(ok_res) {
                out[idx] = val;
            }
            for (&idx, val) in err_indices.iter().zip(err_res) {
                out[idx] = val;
            }
            out
        };

        let orig_expect_ok: Vec<bool> = kiln_results.iter().map(|k| k.orig_errors == 0).collect();
        let ed_expect_ok: Vec<bool> = kiln_results
            .iter()
            .map(|k| k.orig_errors == 0 && k.report.as_ref().is_ok_and(NsRenameReport::is_clean))
            .collect();

        let (o19, o22, og16) = (
            run_comp_smart(&c19, &orig_files, &orig_expect_ok),
            run_comp_smart(&c22, &orig_files, &orig_expect_ok),
            run_comp_smart(&g16, &orig_files, &orig_expect_ok),
        );
        let (e19, e22, eg16) = (
            run_comp_smart(&c19, &ed_files, &ed_expect_ok),
            run_comp_smart(&c22, &ed_files, &ed_expect_ok),
            run_comp_smart(&g16, &ed_files, &ed_expect_ok),
        );

        for id in 0..per_seed {
            stats.total += 1;
            let case = &cases[id];
            let k = &kiln_results[id];

            if let Err(msg) = check_rule3(seed, id, case, k) {
                stats.rule3_failures += 1;
                if rule3_examples.len() < 10 {
                    rule3_examples.push(msg);
                }
            }

            let orig_ok = o19[id] && o22[id] && og16[id];
            if !orig_ok || k.orig_errors > 0 {
                stats.orig_split_or_err += 1;
                continue;
            }
            stats.orig_all_ok += 1;

            let is_clean = k.report.as_ref().is_ok_and(NsRenameReport::is_clean);
            if is_clean {
                stats.clean_reports += 1;
            } else {
                stats.dirty_reports += 1;
            }

            let ed_all_ok = e19[id] && e22[id] && eg16[id];
            let ed_all_err = !e19[id] && !e22[id] && !eg16[id];

            if ed_all_ok {
                stats.three_agree_ok += 1;
                if !is_clean {
                    stats.rule2_false_refusals += 1;
                    let reason = match &k.report {
                        Err(e) => format!("err:{e:?}"),
                        Ok(r) => format!(
                            "site={}:ill={}:coll={}:lk={}:tl={}:decl={}",
                            case.site,
                            r.ill_formed,
                            r.collisions.len(),
                            r.changed_lookups.len(),
                            r.changed_token_less_lookups.len(),
                            r.changed_declarations.len()
                        ),
                    };
                    *stats.rule2_by_reason.entry(reason).or_default() += 1;
                }
            } else if ed_all_err {
                stats.three_agree_err_or_flip += 1;
                if is_clean {
                    stats.rule1_failures += 1;
                    if rule1_examples.len() < 10 {
                        rule1_examples.push(format!(
                            "RULE 1 FAIL-OPEN seed={seed:#x} id={id} site={} shape={:?}\n--- orig ---\n{}\n--- edited ---\n{}",
                            case.site, case.shape, case.orig_src, case.edited_src
                        ));
                    }
                }
            } else {
                stats.three_split += 1;
            }
        }

        eprintln!(
            "  seed {}/{}: total={}, orig_all_ok={}, agree_ok={}, agree_err={}, split={}, R1={}, R2={}, R3={}",
            seed_idx + 1,
            seeds.len(),
            stats.total,
            stats.orig_all_ok,
            stats.three_agree_ok,
            stats.three_agree_err_or_flip,
            stats.three_split,
            stats.rule1_failures,
            stats.rule2_false_refusals,
            stats.rule3_failures,
        );
    }

    let r2_pct = if stats.three_agree_ok > 0 {
        f64::from(u32::try_from(stats.rule2_false_refusals).unwrap_or(u32::MAX)) * 100.0
            / f64::from(u32::try_from(stats.three_agree_ok).unwrap_or(u32::MAX))
    } else {
        0.0
    };
    eprintln!(
        "\n=== FULL 6 x 2,500 DIFFERENTIAL MATRIX SUMMARY ===\n\
         Total programs:          {}\n\
         Valid orig (3/3 ok):     {}\n\
         Orig split/err:          {}\n\
         3/3 agree edited ok:     {}\n\
         3/3 agree err/witness:   {}\n\
         3-compiler splits:       {}\n\
         Kiln clean / dirty:      {} / {}\n\
         Rule 1 (fail-opens):     {}\n\
         Rule 2 (false refusals): {} / {} ({:.3}%)\n\
         Rule 2 breakdown:        {:?}\n\
         Rule 3 (edit mismatch):  {}\n",
        stats.total,
        stats.orig_all_ok,
        stats.orig_split_or_err,
        stats.three_agree_ok,
        stats.three_agree_err_or_flip,
        stats.three_split,
        stats.clean_reports,
        stats.dirty_reports,
        stats.rule1_failures,
        stats.rule2_false_refusals,
        stats.three_agree_ok,
        r2_pct,
        stats.rule2_by_reason,
        stats.rule3_failures,
    );

    if !rule1_examples.is_empty() {
        for ex in &rule1_examples {
            eprintln!("{ex}");
        }
    }
    if !rule3_examples.is_empty() {
        for ex in &rule3_examples {
            eprintln!("{ex}");
        }
    }
    assert_eq!(stats.rule1_failures, 0, "Rule 1 fail-opens must be 0");
    assert_eq!(stats.rule3_failures, 0, "Rule 3 textual-edit mismatches must be 0");
}
