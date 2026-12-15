//! WP-5094: satisfaction-cache and atomic-constraint-cache memo taint and
//! unplaced-key link rule (spec/ast.md §18.14.11, rule O).
//!
//! Verifies that:
//! - Every cached-satisfaction and cached-atom shape charges identically in
//!   cold and warm evaluation orders, in both `SZ=int` and `SZ=long` worlds,
//!   and at both `-fclang-compat=19` and `-fclang-compat=22`, with
//!   `KILN_VERIFY_WRITTEN_REFS=1`.
//! - Clean twins over fully recorded bases (`D6C`, `CmC`) stay
//!   `unaccounted=0` and `cert=1` in every evaluation order.
//! - Direct `atom_cache` hits (multi-level constrained member function
//!   templates where `sat_cache` is bypassed), already-missed outer holders,
//!   and class-scope `static_assert` primers preserve memo taint without
//!   over-charging clean readers.
//! - PCH snapshots carry both `sat_memo_miss` and `atom_memo_miss` across
//!   prefix/consumer boundaries.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run_kiln(dir: &Path, args: &[&str]) -> Out {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_VERIFY_WRITTEN_REFS", "1")
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeyVerdict {
    unaccounted: u32,
    cert: bool,
}

fn find_alias_verdict(dump: &str, alias_name: &str) -> KeyVerdict {
    let prefix = format!("keys  key=alias:{alias_name}@");
    let mut found = None;
    for line in dump.lines() {
        if !line.starts_with(&prefix) || !line.contains(" rows=") {
            continue;
        }
        let unaccounted = line
            .split_whitespace()
            .find_map(|tok| tok.strip_prefix("unaccounted="))
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or_else(|| panic!("missing unaccounted= on line: {line}"));
        let cert = line
            .split_whitespace()
            .find_map(|tok| tok.strip_prefix("cert="))
            .map_or_else(|| panic!("missing cert= on line: {line}"), |v| v == "1");
        assert!(found.is_none(), "multiple alias keys matched {alias_name} in dump:\n{dump}");
        found = Some(KeyVerdict { unaccounted, cert });
    }
    found.unwrap_or_else(|| panic!("missing alias key {alias_name} in dump:\n{dump}"))
}

const PRELUDE: &str = r"
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(SZ)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <class T> using Ret = decltype(((T *)0)->f());
struct D6 : TrB<long>::type {};
struct D6C : TrBC<long>::type {};
struct X {
  int v;
  constexpr X(Meta *) : v(1) {}
  constexpr X(Other *) : v(2) {}
};
template <class T> concept Cm = requires(T *p) { X(p).v; } && X((T *)nullptr).v == 1;
template <class T> concept CmC = __is_base_of(Meta, T);
";

const PRIMER_SAT: &str = r"
static_assert(Cm<D6> || !Cm<D6>);
static_assert(CmC<D6C> || !CmC<D6C>);
";

struct Case {
    name: &'static str,
    dirty_body: &'static str,
    dirty_alias: &'static str,
    require_direct_miss: bool,
    clean_body: &'static str,
    clean_alias: &'static str,
    extra_warm_primer: &'static str,
}

const CASES: &[Case] = &[
    // Satisfaction cache: variable template initializer.
    Case {
        name: "var_template_cached_concept",
        dirty_body: r"
template <class T> constexpr T v2 = Cm<D6> ? 1 : 2;
template <class T> using A = IC<T, v2<T>>;
using k = A<int>;
",
        dirty_alias: "A",
        require_direct_miss: true,
        clean_body: r"
template <class T> constexpr T v2c = CmC<D6C> ? 1 : 2;
template <class T> using AC = IC<T, v2c<T>>;
using kc = AC<int>;
",
        clean_alias: "AC",
        extra_warm_primer: r"
template <class T> constexpr T v1 = Cm<D6> ? 1 : 2;
static_assert(v1<int> > 0);
template <class T> constexpr T v1c = CmC<D6C> ? 1 : 2;
static_assert(v1c<int> > 0);
",
    },
    // Satisfaction cache: namespace-scope variable initializer.
    Case {
        name: "namespace_var_cached_concept",
        dirty_body: r"
constexpr int n = Cm<D6> ? 1 : 2;
template <class T> using A = IC<int, n + 0 * sizeof(T)>;
using k = A<int>;
",
        dirty_alias: "A",
        require_direct_miss: true,
        clean_body: r"
constexpr int nc = CmC<D6C> ? 1 : 2;
template <class T> using AC = IC<int, nc + 0 * sizeof(T)>;
using kc = AC<int>;
",
        clean_alias: "AC",
        extra_warm_primer: "",
    },
    // Satisfaction cache: non-dependent concept-id in a key pattern.
    Case {
        name: "nondep_pattern_concept",
        dirty_body: r"
template <class T> using A = IC<int, (Cm<D6> ? 1 : 2) + 0 * sizeof(T)>;
using k = A<int>;
",
        dirty_alias: "A",
        require_direct_miss: true,
        clean_body: r"
template <class T> using AC = IC<int, (CmC<D6C> ? 1 : 2) + 0 * sizeof(T)>;
using kc = AC<int>;
",
        clean_alias: "AC",
        extra_warm_primer: "",
    },
    // Satisfaction cache: dependent concept-id, second key (no variable involved).
    Case {
        name: "dependent_concept_second_key",
        dirty_body: r"
template <class T> using A2 = IC<int, Cm<T> ? 3 : 4>;
using k2 = A2<D6>;
",
        dirty_alias: "A2",
        require_direct_miss: true,
        clean_body: r"
template <class T> using A2C = IC<int, CmC<T> ? 3 : 4>;
using k2c = A2C<D6C>;
",
        clean_alias: "A2C",
        extra_warm_primer: r"
template <class T> using A1 = IC<int, Cm<T> ? 1 : 2>;
using k1 = A1<D6>;
template <class T> using A1C = IC<int, CmC<T> ? 1 : 2>;
using k1c = A1C<D6C>;
",
    },
    // Satisfaction cache: namespace-scope alias.
    Case {
        name: "namespace_alias_cached_concept",
        dirty_body: r"
using T6 = IC<int, Cm<D6> ? 1 : 2>;
struct U { T6 f() const; };
using k = Ret<U>;
",
        dirty_alias: "Ret",
        require_direct_miss: true,
        clean_body: r"
using T6C = IC<int, CmC<D6C> ? 1 : 2>;
struct UC { T6C f() const; };
template <class T> using RetC = decltype(((T *)0)->f());
using kc = RetC<UC>;
",
        clean_alias: "RetC",
        extra_warm_primer: "",
    },
    // Satisfaction cache: constrained function template, later reader.
    Case {
        name: "constrained_fn_later_reader",
        dirty_body: r"
template <class T> requires Cm<T> Meta f6(T *);
Other f6(...);
template <class T> using A = decltype(f6((T *)nullptr));
using k = A<D6>;
",
        dirty_alias: "A",
        require_direct_miss: false,
        clean_body: r"
template <class T> requires CmC<T> Meta f6c(T *);
Other f6c(...);
template <class T> using AC = decltype(f6c((T *)nullptr));
using kc = AC<D6C>;
",
        clean_alias: "AC",
        extra_warm_primer: "",
    },
    // Satisfaction cache: constrained partial specialization.
    Case {
        name: "constrained_partial_spec",
        dirty_body: r"
template <class T> struct P7 { using type = Other; };
template <Cm T> struct P7<T> { using type = Meta; };
template <class T> using A = typename P7<T>::type;
using k = A<D6>;
",
        dirty_alias: "A",
        require_direct_miss: false,
        clean_body: r"
template <class T> struct P7C { using type = Other; };
template <CmC T> struct P7C<T> { using type = Meta; };
template <class T> using AC = typename P7C<T>::type;
using kc = AC<D6C>;
",
        clean_alias: "AC",
        extra_warm_primer: "",
    },
    // Unplaced satisfaction key link rule: trait through a constrained constructor.
    Case {
        name: "trait_constrained_ctor",
        dirty_body: r"
struct Y { template <class T> requires Cm<T> constexpr Y(T *); };
template <class T> using A = IC<bool, __is_constructible(Y, T *)>;
using k = A<D6>;
",
        dirty_alias: "A",
        require_direct_miss: false,
        clean_body: r"
struct YC { template <class T> requires CmC<T> constexpr YC(T *); };
template <class T> using AC = IC<bool, __is_constructible(YC, T *)>;
using kc = AC<D6C>;
",
        clean_alias: "AC",
        extra_warm_primer: "",
    },
    // Nested concept sharing the underlying concept/atom.
    Case {
        name: "nested_concept_shared_atom",
        dirty_body: r"
template <class T> concept Cm2 = Cm<T> && true;
template <class T> using A = IC<int, Cm2<T> ? 1 : 2>;
using k = A<D6>;
",
        dirty_alias: "A",
        require_direct_miss: false,
        clean_body: r"
template <class T> concept Cm2C = CmC<T> && true;
template <class T> using AC = IC<int, Cm2C<T> ? 1 : 2>;
using kc = AC<D6C>;
",
        clean_alias: "AC",
        extra_warm_primer: "",
    },
    // Satisfaction cache: member typedef of a class template.
    Case {
        name: "class_template_member_typedef",
        dirty_body: r"
template <class T> struct K10 { using type = IC<int, Cm<T> ? 1 : 2>; };
template <class T> using A = typename K10<T>::type;
using k = A<D6>;
",
        dirty_alias: "A",
        require_direct_miss: true,
        clean_body: r"
template <class T> struct K10C { using type = IC<int, CmC<T> ? 1 : 2>; };
template <class T> using AC = typename K10C<T>::type;
using kc = AC<D6C>;
",
        clean_alias: "AC",
        extra_warm_primer: "",
    },
];

fn check_holder_case(dir: &Path, compat: &str, sz: &str, c: &Case, warm: bool) {
    let mut src = String::from(PRELUDE);
    if warm {
        src.push_str(PRIMER_SAT);
        src.push_str(c.extra_warm_primer);
    }
    src.push_str(c.dirty_body);
    src.push_str(c.clean_body);
    let file = format!(
        "{}_{}_{}_{}.cpp",
        c.name,
        if warm { "warm" } else { "cold" },
        if sz.ends_with("long") { "long" } else { "int" },
        if compat.ends_with("22") { "22" } else { "19" },
    );
    std::fs::write(dir.join(&file), &src).unwrap();
    let out = run_kiln(
        dir,
        &[
            "-std=c++20",
            compat,
            sz,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            &file,
        ],
    );
    assert_eq!(out.code, 0, "{file}: {}", out.stderr);
    let dirty = find_alias_verdict(&out.stdout, c.dirty_alias);
    let clean = find_alias_verdict(&out.stdout, c.clean_alias);
    assert!(
        !dirty.cert,
        "{file} ({compat} {sz} warm={warm}): dirty {} must not be certified, got {dirty:?}\n{}",
        c.dirty_alias, out.stdout
    );
    if c.require_direct_miss {
        assert_eq!(
            dirty.unaccounted, 1,
            "{file} ({compat} {sz} warm={warm}): dirty {} must have unaccounted=1, got {dirty:?}",
            c.dirty_alias
        );
    }
    assert_eq!(
        clean,
        KeyVerdict { unaccounted: 0, cert: true },
        "{file} ({compat} {sz} warm={warm}): clean twin {} must stay complete/certified, got {clean:?}",
        c.clean_alias
    );
}

fn check_two_key_orders(dir: &Path, compat: &str, sz: &str) {
    // Dependent concept-id across two keys in both permutations (`k1` then
    // `k2`, and `k2` then `k1`) with no variable involved; both keys must
    // read `unaccounted=1, cert=0`.
    let orders = [
        (
            "k1_then_k2",
            r"
template <class T> using A1 = IC<int, Cm<T> ? 1 : 2>;
template <class T> using A2 = IC<int, Cm<T> ? 3 : 4>;
using k1 = A1<D6>;
using k2 = A2<D6>;
template <class T> using A1C = IC<int, CmC<T> ? 1 : 2>;
template <class T> using A2C = IC<int, CmC<T> ? 3 : 4>;
using k1c = A1C<D6C>;
using k2c = A2C<D6C>;
",
        ),
        (
            "k2_then_k1",
            r"
template <class T> using A1 = IC<int, Cm<T> ? 1 : 2>;
template <class T> using A2 = IC<int, Cm<T> ? 3 : 4>;
using k2 = A2<D6>;
using k1 = A1<D6>;
template <class T> using A1C = IC<int, CmC<T> ? 1 : 2>;
template <class T> using A2C = IC<int, CmC<T> ? 3 : 4>;
using k2c = A2C<D6C>;
using k1c = A1C<D6C>;
",
        ),
    ];
    for (tag, order) in orders {
        let src = format!("{PRELUDE}{order}");
        let file = format!(
            "two_keys_{tag}_{}_{}.cpp",
            if sz.ends_with("long") { "long" } else { "int" },
            if compat.ends_with("22") { "22" } else { "19" },
        );
        std::fs::write(dir.join(&file), &src).unwrap();
        let out = run_kiln(
            dir,
            &[
                "-std=c++20",
                compat,
                sz,
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                &file,
            ],
        );
        assert_eq!(out.code, 0, "{file}: {}", out.stderr);
        for name in ["A1", "A2"] {
            assert_eq!(
                find_alias_verdict(&out.stdout, name),
                KeyVerdict { unaccounted: 1, cert: false },
                "{file}: {name} must read unaccounted=1 cert=0"
            );
        }
        for name in ["A1C", "A2C"] {
            assert_eq!(
                find_alias_verdict(&out.stdout, name),
                KeyVerdict { unaccounted: 0, cert: true },
                "{file}: clean {name} must read unaccounted=0 cert=1"
            );
        }
    }
}

fn check_warm_ctor_trait(dir: &Path, compat: &str, sz: &str) {
    // Constrained-constructor trait with both the concept and the
    // constructor's satisfaction pre-warmed before `A<D6>`.
    let ctor_warm2 = format!(
        "{PRELUDE}
struct Y {{ template <class T> requires Cm<T> constexpr Y(T *); }};
static_assert(__is_constructible(Y, D6 *) || !__is_constructible(Y, D6 *));
template <class T> using A = IC<bool, __is_constructible(Y, T *)>;
using k = A<D6>;
struct YC {{ template <class T> requires CmC<T> constexpr YC(T *); }};
static_assert(__is_constructible(YC, D6C *) || !__is_constructible(YC, D6C *));
template <class T> using AC = IC<bool, __is_constructible(YC, T *)>;
using kc = AC<D6C>;
"
    );
    let file = format!(
        "ctor_trait_warm2_{}_{}.cpp",
        if sz.ends_with("long") { "long" } else { "int" },
        if compat.ends_with("22") { "22" } else { "19" },
    );
    std::fs::write(dir.join(&file), &ctor_warm2).unwrap();
    let out = run_kiln(
        dir,
        &[
            "-std=c++20",
            compat,
            sz,
            "-fsyntax-only",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            &file,
        ],
    );
    assert_eq!(out.code, 0, "{file}: {}", out.stderr);
    assert!(
        !find_alias_verdict(&out.stdout, "A").cert,
        "{file}: warm constrained-ctor A<D6> must not be certified"
    );
    assert_eq!(
        find_alias_verdict(&out.stdout, "AC"),
        KeyVerdict { unaccounted: 0, cert: true },
        "{file}: warm clean constrained-ctor AC<D6C> must stay certified"
    );
}

#[test]
fn memo_taint_order_independent_across_all_holders() {
    let dir = scratch("written-refs-memo-taint-order");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for sz in ["-DSZ=int", "-DSZ=long"] {
            for c in CASES {
                for warm in [false, true] {
                    check_holder_case(&dir, compat, sz, c, warm);
                }
            }
            check_two_key_orders(&dir, compat, sz);
            check_warm_ctor_trait(&dir, compat, sz);
        }
    }
}

const ATOM_EDGES_SNIPPET: &str = r"
// 1. Direct atom_cache hit: 2-level constrained member function template
// bypasses sat_cache (`levels.len() == 2`) and caches in `atom_cache`.
template <class T> struct AtomBox {
  template <class U>
  static Meta g(U) requires (requires(T *p) { X(p).v; } && X((T *)nullptr).v == 1);
  template <class U>
  static Other g(...);
};
template <class T> struct AtomBoxC {
  template <class U>
  static Meta g(U) requires (__is_base_of(Meta, T));
  template <class U>
  static Other g(...);
};
template <class T> using AtomA1 = decltype(AtomBox<T>::template g<int>(0));
template <class T> using AtomA2 = decltype(AtomBox<T>::template g<int>(0));
using ak1 = AtomA1<D6>;
using ak2 = AtomA2<D6>;
template <class T> using AtomA1C = decltype(AtomBoxC<T>::template g<int>(0));
template <class T> using AtomA2C = decltype(AtomBoxC<T>::template g<int>(0));
using ak1c = AtomA1C<D6C>;
using ak2c = AtomA2C<D6C>;

// 2. Already-missed outer holder priming sat_cache and atom_cache:
// first alias takes `noexcept(W<long>())` miss before evaluating `Cm2m<T>`
// and `AtomBox2<T>::g<int>(0)`; clean second alias must still charge.
template <class T> concept Cm2m = requires(T *p) { X(p).v; } && X((T *)nullptr).v == 1;
template <class T> using PreSat = IC<int, (noexcept(W<long>()) ? 1 : 0) + (Cm2m<T> ? 1 : 2)>;
template <class T> using PostSat = IC<int, Cm2m<T> ? 3 : 4>;
using ps1 = PreSat<D6>;
using ps2 = PostSat<D6>;

template <class T> struct AtomBox2 {
  template <class U>
  static Meta g(U) requires (requires(T *p) { X(p).v; } && X((T *)nullptr).v == 1);
  template <class U>
  static Other g(...);
};
template <class T>
using PreAtom = IC<int, (noexcept(W<long>()) ? 1 : 0) + sizeof(decltype(AtomBox2<T>::template g<int>(0)))>;
template <class T> using PostAtom = decltype(AtomBox2<T>::template g<int>(0));
using pa1 = PreAtom<D6>;
using pa2 = PostAtom<D6>;

// 3. Class-template `static_assert` (suppressed class extent via
// `begin_no_value_assert`) priming sat_cache and atom_cache: later aliases
// must still charge while `SupT<int>` itself stays clean.
template <class T> concept CmSup = requires(T *p) { X(p).v; } && X((T *)nullptr).v == 1;
template <class T> struct AtomBoxSup {
  template <class U>
  static Meta g(U) requires (requires(T *p) { X(p).v; } && X((T *)nullptr).v == 1);
  template <class U>
  static Other g(...);
};
template <class U> struct PickD6 { using type = D6; };
template <class U> struct SupT {
  using own = int;
  static_assert(CmSup<typename PickD6<U>::type> || !CmSup<typename PickD6<U>::type>);
  static_assert(sizeof(decltype(AtomBoxSup<typename PickD6<U>::type>::template g<int>(0))) > 0);
};
SupT<int> force_sup;
template <class T> using CleanSupOwn = typename T::own;
using as_sup = CleanSupOwn<SupT<int>>;
template <class T> using AfterSupSat = IC<int, CmSup<T> ? 1 : 2>;
template <class T> using AfterSupAtom = decltype(AtomBoxSup<T>::template g<int>(0));
using as1 = AfterSupSat<D6>;
using as2 = AfterSupAtom<D6>;
";

#[test]
fn memo_taint_atom_cache_multilevel_and_outer_holder_edges() {
    let dir = scratch("written-refs-memo-taint-atom-edges");
    let body = format!("{PRELUDE}{ATOM_EDGES_SNIPPET}");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for sz in ["-DSZ=int", "-DSZ=long"] {
            let file = format!(
                "atom_edges_{}_{}.cpp",
                if sz.ends_with("long") { "long" } else { "int" },
                if compat.ends_with("22") { "22" } else { "19" },
            );
            std::fs::write(dir.join(&file), &body).unwrap();
            let out = run_kiln(
                &dir,
                &[
                    "-std=c++20",
                    compat,
                    sz,
                    "-fsyntax-only",
                    "-fkiln-written-ref-keys",
                    "-fkiln-dump-written-refs",
                    &file,
                ],
            );
            assert_eq!(out.code, 0, "{file}: {}", out.stderr);
            for dirty in [
                "AtomA1",
                "AtomA2",
                "PreSat",
                "PostSat",
                "PreAtom",
                "PostAtom",
                "AfterSupSat",
                "AfterSupAtom",
            ] {
                let v = find_alias_verdict(&out.stdout, dirty);
                assert!(
                    !v.cert,
                    "{file} ({compat} {sz}): {dirty} must not be certified, got {v:?}\n{}",
                    out.stdout
                );
            }
            assert_eq!(
                find_alias_verdict(&out.stdout, "PostSat"),
                KeyVerdict { unaccounted: 1, cert: false },
                "{file}: PostSat must read unaccounted=1 cert=0"
            );
            assert_eq!(
                find_alias_verdict(&out.stdout, "AfterSupSat"),
                KeyVerdict { unaccounted: 1, cert: false },
                "{file}: AfterSupSat must read unaccounted=1 cert=0"
            );
            for clean in ["AtomA1C", "AtomA2C", "CleanSupOwn"] {
                assert_eq!(
                    find_alias_verdict(&out.stdout, clean),
                    KeyVerdict { unaccounted: 0, cert: true },
                    "{file} ({compat} {sz}): clean {clean} must stay certified"
                );
            }
        }
    }
}

const PCH_PREFIX_SNIPPET: &str = r"
template <class T> struct AtomBox {
  template <class U>
  static constexpr int g(U) requires (requires(T *p) { X(p).v; } && X((T *)nullptr).v == 1) { return 1; }
  template <class U>
  static constexpr int g(...) { return 2; }
};
template <class T> struct AtomBoxC {
  template <class U>
  static constexpr int g(U) requires (__is_base_of(Meta, T)) { return 1; }
  template <class U>
  static constexpr int g(...) { return 2; }
};
static_assert(Cm<D6> || !Cm<D6>);
static_assert(CmC<D6C> || !CmC<D6C>);
static_assert(AtomBox<D6>::template g<int>(0) > 0);
static_assert(AtomBoxC<D6C>::template g<int>(0) > 0);
";

const PCH_CONSUMER_SNIPPET: &str = r"
template <class T> using ConsumerSat = IC<int, Cm<T> ? 1 : 2>;
template <class T> using ConsumerSatC = IC<int, CmC<T> ? 1 : 2>;
template <class T> using ConsumerAtom = IC<int, AtomBox<T>::template g<int>(0)>;
template <class T> using ConsumerAtomC = IC<int, AtomBoxC<T>::template g<int>(0)>;
using cs = ConsumerSat<D6>;
using csc = ConsumerSatC<D6C>;
using ca = ConsumerAtom<D6>;
using cac = ConsumerAtomC<D6C>;
";

#[test]
fn memo_taint_pch_carries_sat_and_atom_bits() {
    let dir = scratch("written-refs-memo-taint-pch");
    std::fs::write(dir.join("p.h"), format!("{PRELUDE}{PCH_PREFIX_SNIPPET}")).unwrap();
    std::fs::write(dir.join("m.cpp"), PCH_CONSUMER_SNIPPET).unwrap();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let made_out = Command::new(kilnpp())
            .args([
                "-std=c++20",
                compat,
                "-DSZ=long",
                "-fkiln-pch-snapshot=write",
                "-fkiln-written-ref-keys",
                "-x",
                "c++-header",
                "p.h",
                "-o",
                "p.pch",
            ])
            .current_dir(&dir)
            .env("KILN_SNAP_TIMING", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(
            made_out.status.code(),
            Some(0),
            "{compat} pch build: {}",
            String::from_utf8_lossy(&made_out.stderr)
        );

        let restored = run_kiln(
            &dir,
            &[
                "-std=c++20",
                compat,
                "-DSZ=long",
                "-fsyntax-only",
                "-fkiln-pch-snapshot=load",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-include-pch",
                "p.pch",
                "m.cpp",
            ],
        );
        assert_eq!(restored.code, 0, "{compat} pch consumer: {}", restored.stderr);
        assert!(
            restored.stderr.contains("snapshot-timing: restore"),
            "{compat}: expected snapshot restore:\n{}",
            restored.stderr
        );

        let textual = run_kiln(
            &dir,
            &[
                "-std=c++20",
                compat,
                "-DSZ=long",
                "-fsyntax-only",
                "-fkiln-written-ref-keys",
                "-fkiln-dump-written-refs",
                "-include",
                "p.h",
                "m.cpp",
            ],
        );
        assert_eq!(textual.code, 0, "{compat} textual consumer: {}", textual.stderr);

        for name in ["ConsumerSat", "ConsumerAtom"] {
            let rv = find_alias_verdict(&restored.stdout, name);
            let tv = find_alias_verdict(&textual.stdout, name);
            assert_eq!(rv, tv, "{compat}: {name} PCH verdict differed from textual");
            assert!(!rv.cert, "{compat}: {name} must not be certified after PCH restore");
        }
        for name in ["ConsumerSatC", "ConsumerAtomC"] {
            let rv = find_alias_verdict(&restored.stdout, name);
            let tv = find_alias_verdict(&textual.stdout, name);
            assert_eq!(rv, tv, "{compat}: clean {name} PCH verdict differed from textual");
            assert_eq!(
                rv,
                KeyVerdict { unaccounted: 0, cert: true },
                "{compat}: clean {name} must stay certified after PCH restore"
            );
        }
    }
}

const VAR_DELEGATE_BODY: &str = r"
template <class T> constexpr bool vw = Cm<T>;
template <class T> using AVw = IC<bool, vw<T>>;
template <class T> constexpr bool vwc = CmC<T>;
template <class T> using AVwC = IC<bool, vwc<T>>;

template <class T> struct Is { static constexpr bool value = Cm<T>; };
template <class T> constexpr bool is_v = Is<T>::value;
template <class T> using AIs = IC<bool, is_v<T>>;
template <class T> struct IsC { static constexpr bool value = CmC<T>; };
template <class T> constexpr bool is_vc = IsC<T>::value;
template <class T> using AIsC = IC<bool, is_vc<T>>;

template <class T> struct Ps : IC<bool, false> {};
template <class T> struct Ps<T *> : IC<bool, Cm<T>> {};
template <class T> constexpr bool ps_v = Ps<T>::value;
template <class T> using APs = IC<bool, ps_v<T>>;
template <class T> struct PsC : IC<bool, false> {};
template <class T> struct PsC<T *> : IC<bool, CmC<T>> {};
template <class T> using APsBaseC = IC<bool, PsC<T>::value>;

// By-name member alias using a tainted cached concept must not over-charge
// the class itself or an enclosing variable reading only its clean member.
template <class T> struct CleanLayoutBox {
  using own = int;
  using member_alias = IC<int, Cm<T> ? 1 : 2>;
  int field;
};
template <class T> using ALayout = typename CleanLayoutBox<T>::own;
";

const VAR_DELEGATE_USES: &str = r"
using k_vw = AVw<D6>;
using k_vwc = AVwC<D6C>;
using k_is = AIs<D6>;
using k_isc = AIsC<D6C>;
using k_ps = APs<D6 *>;
using k_psc = APsBaseC<D6C *>;
using k_lay = ALayout<D6>;
";

const VAR_DELEGATE_PRIME_VARS: &str = r"
static_assert(vw<D6> || !vw<D6>);
static_assert(vwc<D6C> || !vwc<D6C>);
static_assert(is_v<D6> || !is_v<D6>);
static_assert(is_vc<D6C> || !is_vc<D6C>);
static_assert(ps_v<D6 *> || !ps_v<D6 *>);
static_assert(PsC<D6C *>::value || !PsC<D6C *>::value);
";

#[test]
fn memo_taint_var_template_and_trait_v_delegates() {
    let dir = scratch("written-refs-memo-taint-var-deleg");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for sz in ["-DSZ=int", "-DSZ=long"] {
            for (tag, prime_sat, prime_vars) in [
                ("cold", false, false),
                ("warm_sat", true, false),
                ("warm_sat_and_var", true, true),
            ] {
                let mut src = String::from(PRELUDE);
                if prime_sat {
                    src.push_str(PRIMER_SAT);
                }
                src.push_str(VAR_DELEGATE_BODY);
                if prime_vars {
                    src.push_str(VAR_DELEGATE_PRIME_VARS);
                }
                src.push_str(VAR_DELEGATE_USES);
                let file = format!(
                    "var_deleg_{tag}_{}_{}.cpp",
                    if sz.ends_with("long") { "long" } else { "int" },
                    if compat.ends_with("22") { "22" } else { "19" },
                );
                std::fs::write(dir.join(&file), &src).unwrap();
                let out = run_kiln(
                    &dir,
                    &[
                        "-std=c++20",
                        compat,
                        sz,
                        "-fsyntax-only",
                        "-fkiln-written-ref-keys",
                        "-fkiln-dump-written-refs",
                        &file,
                    ],
                );
                assert_eq!(out.code, 0, "{file}: {}", out.stderr);
                for dirty in ["AVw", "AIs", "APs"] {
                    assert_eq!(
                        find_alias_verdict(&out.stdout, dirty),
                        KeyVerdict { unaccounted: 1, cert: false },
                        "{file} ({compat} {sz} {tag}): {dirty} must read unaccounted=1 cert=0\n{}",
                        out.stdout
                    );
                }
                for clean in ["AVwC", "AIsC", "APsBaseC", "ALayout"] {
                    assert_eq!(
                        find_alias_verdict(&out.stdout, clean),
                        KeyVerdict { unaccounted: 0, cert: true },
                        "{file} ({compat} {sz} {tag}): clean {clean} must stay certified\n{}",
                        out.stdout
                    );
                }
                assert!(
                    out.stdout.lines().any(|l| {
                        l.starts_with("keys  key=base-clause:Ps@")
                            && l.contains("unaccounted=1 cert=0")
                    }),
                    "{file} ({compat} {sz} {tag}): partial-trait Ps<D6 *> base-clause must charge\n{}",
                    out.stdout
                );
                assert!(
                    out.stdout.lines().any(|l| {
                        l.starts_with("keys  key=base-clause:PsC@")
                            && l.contains("unaccounted=0 cert=1")
                    }),
                    "{file} ({compat} {sz} {tag}): clean partial-trait PsC<D6C *> base-clause must stay certified\n{}",
                    out.stdout
                );
            }
        }
    }
}

const PROBE_EXTENTS_COMMON: &str = r"
struct PlainNoex { PlainNoex(const void *) noexcept(sizeof(int) == sizeof(SZ)); };
template <class T> struct PickInt { using type = int; };
namespace rep_probe {
  struct Tag {};
  struct Small {};
  struct Big {};
  Small pick(...);
}
template <class T> concept CmNoexNone = noexcept(PlainNoex((T *)nullptr));
template <class T> concept CmNoexBlk = noexcept(PlainNoex((T *)nullptr));
template <class T> concept CmNoexBody = noexcept(PlainNoex((T *)nullptr));
template <class T> concept CmNoexRep = noexcept(PlainNoex((T *)nullptr));
template <class T> concept CmNoexSup = noexcept(PlainNoex((T *)nullptr));
template <class T> concept CmNoexC = (sizeof(T) > 0);
";

const PROBE_EXTENTS_PRIMERS: &str = r"
// 1. ExtentHolder::None (namespace-scope static_assert).
static_assert(CmNoexNone<int> || !CmNoexNone<int>);
static_assert(CmNoexC<int> || !CmNoexC<int>);

// 2. ExtentHolder::Blocked (on-demand default function argument).
template <class U> constexpr bool prime_darg(bool b = CmNoexBlk<typename PickInt<U>::type>) {
  return b;
}
static_assert(prime_darg<int>() || !prime_darg<int>());

// 3. Body extent (`body = true` hidden by `note_key_constexpr_eval`).
template <class U> constexpr int prime_body() {
  static_assert(CmNoexBody<typename PickInt<U>::type> || !CmNoexBody<typename PickInt<U>::type>);
  return 1;
}
static_assert(prime_body<int>() == 1);

// 4. ExtentHolder::Repeat (DefaultArg re-substituted under KeyMode::Skip
//    after an ADL overload addition makes the repeat evaluate CmNoexRep<Big>
//    for the first time directly under ExtentHolder::Repeat).
template <class T, bool B = CmNoexRep<decltype(pick(T{}))>>
struct RepProbe {};
using rep_first = RepProbe<rep_probe::Tag>;
namespace rep_probe { Big pick(Tag); }
using rep_second = RepProbe<rep_probe::Tag>;

// 5. Suppressed class-template static_assert (`begin_no_value_assert`).
template <class U> struct SupNoex {
  using own = int;
  static_assert(CmNoexSup<typename PickInt<U>::type> || !CmNoexSup<typename PickInt<U>::type>);
};
SupNoex<int> force_sup_noex;
";

const PROBE_EXTENTS_USES: &str = r"
template <class T> using ANone = IC<int, CmNoexNone<T> ? 1 : 2>;
template <class T> using ABlk = IC<int, CmNoexBlk<T> ? 1 : 2>;
template <class T> using ABody = IC<int, CmNoexBody<T> ? 1 : 2>;
template <class T> using ARep = IC<int, CmNoexRep<T> ? 1 : 2>;
template <class T> using ASup = IC<int, CmNoexSup<T> ? 1 : 2>;
template <class T> using AClean = IC<int, CmNoexC<T> ? 1 : 2>;
using kn = ANone<int>;
using kb = ABlk<int>;
using kbd = ABody<int>;
using kr = ARep<rep_probe::Big>;
using ks = ASup<int>;
using kc = AClean<int>;
";

const PROBE_EXTENTS_SUP_CLEAN: &str = r"
template <class T> using CleanSupNoexOwn = typename T::own;
using k_sup_own = CleanSupNoexOwn<SupNoex<int>>;
";

#[test]
fn memo_taint_probe_extents_none_blocked_repeat_and_suppressed() {
    let dir = scratch("written-refs-memo-taint-probes");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for sz in ["-DSZ=int", "-DSZ=long"] {
            for warm in [false, true] {
                let mut src = format!("{PRELUDE}{PROBE_EXTENTS_COMMON}");
                if warm {
                    src.push_str(PROBE_EXTENTS_PRIMERS);
                    src.push_str(PROBE_EXTENTS_SUP_CLEAN);
                }
                src.push_str(PROBE_EXTENTS_USES);
                let file = format!(
                    "probes_{}_{}_{}.cpp",
                    if warm { "warm" } else { "cold" },
                    if sz.ends_with("long") { "long" } else { "int" },
                    if compat.ends_with("22") { "22" } else { "19" },
                );
                std::fs::write(dir.join(&file), &src).unwrap();
                let out = run_kiln(
                    &dir,
                    &[
                        "-std=c++20",
                        compat,
                        sz,
                        "-fsyntax-only",
                        "-fkiln-written-ref-keys",
                        "-fkiln-dump-written-refs",
                        &file,
                    ],
                );
                assert_eq!(out.code, 0, "{file}: {}", out.stderr);
                for dirty in ["ANone", "ABlk", "ABody", "ARep", "ASup"] {
                    assert_eq!(
                        find_alias_verdict(&out.stdout, dirty),
                        KeyVerdict { unaccounted: 1, cert: false },
                        "{file} ({compat} {sz} warm={warm}): {dirty} must read unaccounted=1 cert=0\n{}",
                        out.stdout
                    );
                }
                assert_eq!(
                    find_alias_verdict(&out.stdout, "AClean"),
                    KeyVerdict { unaccounted: 0, cert: true },
                    "{file} ({compat} {sz} warm={warm}): AClean must stay certified"
                );
                if warm {
                    assert_eq!(
                        find_alias_verdict(&out.stdout, "CleanSupNoexOwn"),
                        KeyVerdict { unaccounted: 0, cert: true },
                        "{file} ({compat} {sz}): SupNoex<int> must stay clean"
                    );
                }
            }
        }
    }
}

const READ_SCOPE_COMMON: &str = r"
struct PlainNoexRS { PlainNoexRS(const void *) noexcept(sizeof(int) == sizeof(SZ)); };
template <class T> concept CmNoexRS = noexcept(PlainNoexRS((T *)nullptr));
template <class T> concept CmNoexFn = noexcept(PlainNoexRS((T *)nullptr));
template <class T> concept CmNoexRSC = (sizeof(T) > 0);
template <class T> concept CmNoexFnC = (sizeof(T) > 0);
template <class T> struct AtomNoexBoxRS {
  template <class U>
  static char g(U) requires (noexcept(PlainNoexRS((T *)nullptr)));
  template <class U>
  static short g(...);
};
template <class T> struct AtomNoexBoxRSC {
  template <class U>
  static char g(U) requires (sizeof(T) > 0);
  template <class U>
  static short g(...);
};
";

const READ_SCOPE_PRIMERS: &str = r"
static_assert(Cm<D6> || !Cm<D6>);
static_assert(CmC<D6C> || !CmC<D6C>);
static_assert(CmNoexRS<int> || !CmNoexRS<int>);
static_assert(CmNoexFn<int> || !CmNoexFn<int>);
static_assert(CmNoexRSC<int> || !CmNoexRSC<int>);
static_assert(CmNoexFnC<int> || !CmNoexFnC<int>);
static_assert(sizeof(AtomNoexBoxRS<int>::g<int>(0)) > 0);
static_assert(sizeof(AtomNoexBoxRSC<int>::g<int>(0)) > 0);
";

const READ_SCOPE_BODY: &str = r"
// Variable template evaluating a noexcept concept directly under an outer
// VarInit scope before plain namespace-scope variables read the cached concept
// (actively pins `charge_var_init_reads_for_memo` and the outer-`VarInit`
// unevaluated-operand deferral exemption).
template <class T> constexpr bool vw_noex = CmNoexRS<T>;
template <class T> constexpr bool vw_noex_c = CmNoexRSC<T>;
template <class T> using AVwNoex = IC<bool, vw_noex<T>>;
template <class T> using AVwNoexC = IC<bool, vw_noex_c<T>>;
using k_vwn = AVwNoex<int>;
using k_vwnc = AVwNoexC<int>;

// Constexpr function template priming a noexcept concept before plain
// namespace-scope variables read the cached concept.
template <class T> constexpr bool fn_noex() { return CmNoexFn<T>; }
template <class T> constexpr bool fn_noex_c() { return CmNoexFnC<T>; }
static_assert(fn_noex<int>() || !fn_noex<int>());
static_assert(fn_noex_c<int>() || !fn_noex_c<int>());

// Plain non-template variables (sat_cache with and without class reads, plus
// direct 2-level atom_cache).
constexpr bool plain_sat = Cm<D6>;
constexpr bool plain_sat_c = CmC<D6C>;
constexpr bool plain_noex = CmNoexRS<int>;
constexpr bool plain_noex_fn = CmNoexFn<int>;
constexpr bool plain_noex_c = CmNoexRSC<int>;
constexpr bool plain_noex_fn_c = CmNoexFnC<int>;
constexpr bool plain_atom = sizeof(AtomNoexBoxRS<int>::g<int>(0)) == 1;
constexpr bool plain_atom_c = sizeof(AtomNoexBoxRSC<int>::g<int>(0)) == 1;

// Non-dependent variable template initializer.
template <class T> constexpr bool v_nondep = Cm<D6>;
template <class T> constexpr bool v_nondep_c = CmC<D6C>;

// Written declaration parts (separate enums so each enumerator is independent).
enum EReadScopeSat { EvSat = Cm<D6> };
enum EReadScopeSatC { EvSatC = CmC<D6C> };
enum EReadScopeNoex { EvNoex = CmNoexRS<int> };
enum EReadScopeNoexC { EvNoexC = CmNoexRSC<int> };
enum EReadScopeAtom { EvAtom = sizeof(AtomNoexBoxRS<int>::g<int>(0)) == 1 };
enum EReadScopeAtomC { EvAtomC = sizeof(AtomNoexBoxRSC<int>::g<int>(0)) == 1 };
constexpr bool f_darg_rs(bool b = Cm<D6>) { return b; }
constexpr bool f_darg_rs_c(bool b = CmC<D6C>) { return b; }
struct SNsdmiRS { bool b = Cm<D6>; };
struct SNsdmiRSC { bool b = CmC<D6C>; };
template <class T> constexpr bool f_body_rs() { return Cm<D6>; }
template <class T> constexpr bool f_body_rs_c() { return CmC<D6C>; }

template <class T> using APlainSat = IC<int, (plain_sat ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using APlainSatC = IC<int, (plain_sat_c ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using APlainNoex = IC<int, (plain_noex ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using APlainNoexFn = IC<int, (plain_noex_fn ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using APlainNoexC = IC<int, (plain_noex_c ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using APlainNoexFnC = IC<int, (plain_noex_fn_c ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using APlainAtom = IC<int, (plain_atom ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using APlainAtomC = IC<int, (plain_atom_c ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using AVNonDep = IC<bool, v_nondep<T>>;
template <class T> using AVNonDepC = IC<bool, v_nondep_c<T>>;
template <class T> using AEnumSat = IC<int, (EvSat ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using AEnumSatC = IC<int, (EvSatC ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using AEnumNoex = IC<int, (EvNoex ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using AEnumNoexC = IC<int, (EvNoexC ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using AEnumAtom = IC<int, (EvAtom ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using AEnumAtomC = IC<int, (EvAtomC ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using ADargRS = IC<int, (f_darg_rs() ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using ADargRSC = IC<int, (f_darg_rs_c() ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using ANsdmiRS = IC<int, (SNsdmiRS{}.b ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using ANsdmiRSC = IC<int, (SNsdmiRSC{}.b ? 1 : 0) + 0 * sizeof(T)>;
template <class T> using ABodyRS = IC<bool, f_body_rs<T>()>;
template <class T> using ABodyRSC = IC<bool, f_body_rs_c<T>()>;

using k_psat = APlainSat<int>;
using k_psatc = APlainSatC<int>;
using k_pnoex = APlainNoex<int>;
using k_pnoexfn = APlainNoexFn<int>;
using k_pnoexc = APlainNoexC<int>;
using k_pnoexfnc = APlainNoexFnC<int>;
using k_patom = APlainAtom<int>;
using k_patomc = APlainAtomC<int>;
using k_vnd = AVNonDep<int>;
using k_vndc = AVNonDepC<int>;
using k_esat = AEnumSat<int>;
using k_esatc = AEnumSatC<int>;
using k_enoex = AEnumNoex<int>;
using k_enoexc = AEnumNoexC<int>;
using k_eatom = AEnumAtom<int>;
using k_eatomc = AEnumAtomC<int>;
using k_darg = ADargRS<int>;
using k_dargc = ADargRSC<int>;
using k_nsdmi = ANsdmiRS<int>;
using k_nsdmic = ANsdmiRSC<int>;
using k_body = ABodyRS<int>;
using k_bodyc = ABodyRSC<int>;
";

/// Pins `charge_var_init_reads_for_memo` and the outer-`VarInit` memo deferral
/// exemption on variable-template forwards (`AVwNoex`), and checks end-to-end
/// order-independence and clean twins across `constexpr` function templates,
/// plain variables, non-dependent variable templates, and written declaration
/// parts (whose dirty shapes are already charged by existing extent/part paths
/// alongside the defensive fail-closed `ConstexprBody` deferral exemption and
/// declaration-part read-scope guard).
#[test]
fn memo_taint_var_and_part_read_scopes() {
    let dir = scratch("written-refs-memo-taint-read-scopes");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for sz in ["-DSZ=int", "-DSZ=long"] {
            for warm in [false, true] {
                let mut src = format!("{PRELUDE}{READ_SCOPE_COMMON}");
                if warm {
                    src.push_str(READ_SCOPE_PRIMERS);
                }
                src.push_str(READ_SCOPE_BODY);
                let file = format!(
                    "read_scopes_{}_{}_{}.cpp",
                    if warm { "warm" } else { "cold" },
                    if sz.ends_with("long") { "long" } else { "int" },
                    if compat.ends_with("22") { "22" } else { "19" },
                );
                std::fs::write(dir.join(&file), &src).unwrap();
                let out = run_kiln(
                    &dir,
                    &[
                        "-std=c++20",
                        compat,
                        sz,
                        "-fsyntax-only",
                        "-fkiln-written-ref-keys",
                        "-fkiln-dump-written-refs",
                        &file,
                    ],
                );
                assert_eq!(out.code, 0, "{file}: {}", out.stderr);
                for dirty in [
                    "AVwNoex",
                    "APlainSat",
                    "APlainNoex",
                    "APlainNoexFn",
                    "APlainAtom",
                    "AVNonDep",
                    "AEnumSat",
                    "AEnumNoex",
                    "AEnumAtom",
                    "ADargRS",
                    "ANsdmiRS",
                    "ABodyRS",
                ] {
                    assert_eq!(
                        find_alias_verdict(&out.stdout, dirty),
                        KeyVerdict { unaccounted: 1, cert: false },
                        "{file} ({compat} {sz} warm={warm}): {dirty} must read unaccounted=1 cert=0\n{}",
                        out.stdout
                    );
                }
                for clean in [
                    "AVwNoexC",
                    "APlainSatC",
                    "APlainNoexC",
                    "APlainNoexFnC",
                    "APlainAtomC",
                    "AVNonDepC",
                    "AEnumSatC",
                    "AEnumNoexC",
                    "AEnumAtomC",
                    "ADargRSC",
                    "ANsdmiRSC",
                    "ABodyRSC",
                ] {
                    assert_eq!(
                        find_alias_verdict(&out.stdout, clean),
                        KeyVerdict { unaccounted: 0, cert: true },
                        "{file} ({compat} {sz} warm={warm}): clean {clean} must stay certified\n{}",
                        out.stdout
                    );
                }
            }
        }
    }
}
