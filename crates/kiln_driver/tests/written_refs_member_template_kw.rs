//! Written-reference key, place, and certificate invariants for concrete
//! non-template names after `.template` / `->template` in SFINAE and
//! requires-clauses (WP-5530).
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use scratch::scratch;

const TARGET: &str = "--target=x86_64-unknown-linux-gnu";

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn dump_keys(name: &str, src: &str, compat: &str) -> String {
    let dir = scratch(&format!("{name}-{compat}"));
    std::fs::write(dir.join("t.cpp"), src).unwrap();
    let o = Command::new(kilnpp())
        .args([
            "-std=c++20",
            compat,
            TARGET,
            "-fsyntax-only",
            "-fkiln-written-refs",
            "-fkiln-written-ref-keys",
            "-fkiln-dump-written-refs",
            "t.cpp",
        ])
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(0), "{name} {compat} failed:\n{stderr}");
    assert_eq!(stderr, "", "{name} {compat} unexpected diagnostics:\n{stderr}");
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// Completing the object's class before diagnosing a non-template member after
/// `->template` charges completion misses onto the enclosing failed deduction
/// and concept-satisfaction keys (`unaccounted=1`, `cert=0`) across data,
/// anonymous-union, member-function, typedef, overloaded, and private members.
#[test]
fn class_completion_charges_enclosing_deduction_and_sat_keys() {
    let cases = [
        ("data", "struct Pl { int m; };"),
        ("anon", "struct Pl { union { int m; }; };"),
        ("fn", "struct Pl { int m(int); };"),
        ("typedef", "struct Pl { typedef int m; };"),
        ("ovl", "struct Pl { int m(int); int m(long); };"),
        ("priv", "class Pl { int m; };"),
    ];
    for (tag, pl) in cases {
        let src = format!(
            "template <class T> struct W {{ W() noexcept(sizeof(T) == sizeof(int)); }};\n\
             template <bool B, class A, class C> struct Pick {{ using type = A; }};\n\
             template <class A, class C> struct Pick<false, A, C> {{ using type = C; }};\n\
             struct Tm {{ template<class U> int m(U); }}; {pl}\n\
             template <class T> struct TrB {{ using type = typename Pick<noexcept(W<T>()), Tm, Pl>::type; }};\n\
             template <class T> using NX = typename TrB<T>::type;\n\
             struct Y : NX<long> {{}};\n\
             template<class T> auto f1(T* p, int) -> decltype(p->template m<int>(1)) {{ return 0; }}\n\
             template<class T> char f1(T*, long) {{ return 0; }}\n\
             static_assert(sizeof(f1((Y*)0, 0)) == 1);\n"
        );
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let dump = dump_keys(&format!("wp5530-cert-{tag}"), &src, compat);
            assert!(
                dump.lines().any(|l| {
                    l.contains("key=deduce:f1(")
                        && l.contains("<Y>#signature/e0 rows=1 unaccounted=1 failed cert=0")
                }),
                "{tag} {compat}: expected unaccounted=1 cert=0 on deduce:f1<Y>:\n{dump}"
            );
            assert!(
                dump.contains("fail=sema_template_kw_refers_to_non_template"),
                "{tag} {compat}: missing fail reason:\n{dump}"
            );
        }
    }

    let req_src = "\
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class C> struct Pick { using type = A; };
template <class A, class C> struct Pick<false, A, C> { using type = C; };
struct Tm { template<class U> int m(U); }; struct Pl { int m; };
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Tm, Pl>::type; };
template <class T> using NX = typename TrB<T>::type;
struct Y : NX<long> {};
template<class T> concept HasM = requires(T* p) { p->template m<int>(1); };
template<class T> char f1(T*) { return 0; }
template<HasM T> int f1(T*) { return 0; }
static_assert(sizeof(f1((Y*)0)) == 1);
";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let dump = dump_keys("wp5530-cert-req", req_src, compat);
        assert!(
            dump.lines().any(|l| {
                l.contains("key=sat:HasM@8:27<Y> rows=1 unaccounted=1 unsatisfied cert=0")
            }),
            "{compat}: expected unaccounted=1 cert=0 on sat:HasM<Y>:\n{dump}"
        );
    }
}

/// Class completion on `p->template m<int>(1)` preserves substitution places
/// for both partial specializations (`partial:W<int *>`) and variadic base
/// clauses (`base-clause:V<pack<B0>...>`) with no `unplaced` keys.
#[test]
fn class_completion_preserves_partial_and_variadic_places() {
    let partial_src = "\
template<class T> struct W { T m; }; template<class T> struct W<T*> { int m; };
template<class T> auto f(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
int force = sizeof(W<int*>); int use(W<int*>* w) { return (int)f(w, 0); }
";
    let variadic_src = "\
struct B0 { int m; };
template<class... Bs> struct V : Bs... {};
template<class T> auto f(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
int force = sizeof(V<B0>); int use(V<B0>* w) { return (int)f(w, 0); }
";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let pd = dump_keys("wp5530-place-partial", partial_src, compat);
        assert!(
            pd.lines().any(|l| l.contains("key=partial:W@1:63<int *> place=subst:deduce:f(")),
            "{compat}: missing subst place on partial:W<int *>:\n{pd}"
        );
        assert!(!pd.contains("unplaced"), "{compat}: unexpected unplaced key:\n{pd}");

        let vd = dump_keys("wp5530-place-variadic", variadic_src, compat);
        assert!(
            vd.lines()
                .any(|l| l.contains("key=base-clause:V@2:30<pack<B0>...> place=subst:deduce:f(")),
            "{compat}: missing subst place on base-clause:V<pack<B0>...>:\n{vd}"
        );
        assert!(!vd.contains("unplaced"), "{compat}: unexpected unplaced key:\n{vd}");
    }
}

/// An object whose class is still being defined fails in `member_object` with
/// `sema_member_reference_incomplete` and leaves the failed row without
/// `found=` or `naming=`.
#[test]
fn class_being_defined_fails_incomplete_without_found_or_naming() {
    let src = "\
template<class T> auto f(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
struct S {
  int m;
  static constexpr int k = sizeof(f((S*)nullptr, 0));
};
static_assert(S::k == sizeof(long));
";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let dump = dump_keys("wp5530-being-defined", src, compat);
        let row = dump
            .lines()
            .find(|l| l.contains("template  'm' -> (unresolved)") && l.contains("key=deduce:f("))
            .unwrap_or_else(|| panic!("{compat}: missing failed row:\n{dump}"));
        assert!(!row.contains("found="), "{compat}: unexpected found= in {row}");
        assert!(!row.contains("naming="), "{compat}: unexpected naming= in {row}");
        assert!(
            dump.contains("fail=sema_member_reference_incomplete"),
            "{compat}: expected sema_member_reference_incomplete:\n{dump}"
        );
    }
}

/// Diagnosing a non-template member before member lookup keeps SFINAE deduction
/// keys certified without instantiating a deduced static data member, deduced
/// `auto` member function bodies, or trailing requires-clauses on the member.
#[test]
fn non_template_member_skip_keeps_keys_certified() {
    let sdata_src = "\
template<class U> struct W { static inline auto m = sizeof(U); }; using S = W<int>;
template<class T> auto f(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
int use(S* s) { return (int)f(s, 0); }
";
    let auto_ret_src = "\
template<class U> struct Probe { static constexpr int v = sizeof(U); };
template<class U> struct W { static auto m(int) { return Probe<U>::v; } auto n(int) { return Probe<U*>::v; } };
template<class T> auto f(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
template<class T> auto g(T* p, int) -> decltype(p->template n<int>(1)) { return 0; }
template<class T> long g(T*, long) { return 0; }
int use(W<int>* s) { return (int)f(s, 0) + (int)g(s, 0); }
";
    let constrained_src = "\
template<class U> struct W { static int m(int) requires (U::nope); };
template<class T> auto f(T* p, int) -> decltype(p->template m<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
int use(W<int>* s) { return (int)f(s, 0); }
";
    let control_src = "\
template<class U> struct W { static inline auto m = sizeof(U); int zz; static auto sf(U u) { return u; } };
template<class T> auto f(T* p, int) -> decltype(p->template zz<int>(1)) { return 0; }
template<class T> long f(T*, long) { return 0; }
int use(W<int>* s) { return (int)f(s, 0); }
";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let sd = dump_keys("wp5530-skip-sdata", sdata_src, compat);
        assert!(
            sd.lines().any(|l| {
                l.contains("key=deduce:f(")
                    && l.contains("<W<int>>#signature/e0 rows=1 unaccounted=0 failed cert=1")
            }),
            "{compat}: sdata expected cert=1:\n{sd}"
        );

        let ar = dump_keys("wp5530-skip-autoret", auto_ret_src, compat);
        for fn_name in ["deduce:f(", "deduce:g("] {
            assert!(
                ar.lines().any(|l| {
                    l.contains(fn_name)
                        && l.contains("<W<int>>#signature/e0 rows=1 unaccounted=0 failed cert=1")
                }),
                "{compat}: {fn_name} expected cert=1:\n{ar}"
            );
        }
        assert!(
            !ar.contains("spec=W<int>::m") && !ar.contains("spec=W<int>::n"),
            "{compat}: auto_ret should not instantiate member bodies:\n{ar}"
        );

        let hc = dump_keys("wp5530-skip-constrained", constrained_src, compat);
        assert!(
            hc.lines().any(|l| {
                l.contains("key=deduce:f(")
                    && l.contains("<W<int>>#signature/e0 rows=1 unaccounted=0 failed cert=1")
            }),
            "{compat}: constrained expected cert=1:\n{hc}"
        );
        assert!(
            !hc.contains("key=sat:W") && !hc.contains("sat:W<int>::m"),
            "{compat}: constrained should not create member sat key:\n{hc}"
        );

        let ctrl = dump_keys("wp5530-skip-control", control_src, compat);
        assert!(
            ctrl.lines().any(|l| {
                l.contains("key=deduce:f(")
                    && l.contains("<W<int>>#signature/e0 rows=1 unaccounted=0 failed cert=1")
            }),
            "{compat}: control expected cert=1:\n{ctrl}"
        );
    }
}

/// Chained `operator->` and array-to-pointer objects preserve `operator->`,
/// `found=`, and `naming=` rows on failed `p->template td<int>(1)` probes.
#[test]
fn arrow_chain_and_array_object_preserve_rows() {
    let arrow_src = "\
template<class U> struct W { U m; typedef U td; };
template<class U> struct inner { U* operator->() const; };
template<class U> struct outer { inner<U> operator->() const; };
template<class T> auto f(T p, int) -> decltype(p->template td<int>(1)) { return 0; }
template<class T> long f(T, long) { return 0; }
int use(outer<W<int>> s) { return (int)f(s, 0); }
";
    let array_src = "\
template<class U> struct W { U m; typedef U td; };
template<class T> auto f(T& p, int) -> decltype(p->template td<int>(1)) { return 0; }
template<class T> long f(T&, long) { return 0; }
W<int> arr[2];
int use() { return (int)f(arr, 0); }
";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let ad = dump_keys("wp5530-arrow-chain", arrow_src, compat);
        assert!(
            ad.contains("operator  '->' -> outer<W<int>>::operator->"),
            "{compat}: missing outer operator-> row:\n{ad}"
        );
        assert!(
            ad.contains("operator  '->' -> inner<W<int>>::operator->"),
            "{compat}: missing inner operator-> row:\n{ad}"
        );
        assert!(
            ad.lines().any(|l| {
                l.contains("template  'td' -> (unresolved)")
                    && l.contains("found=W<int>::td@1:45")
                    && l.contains("naming=W<int>@1:26")
            }),
            "{compat}: missing found=/naming= on arrow_chain:\n{ad}"
        );

        let rd = dump_keys("wp5530-array-obj", array_src, compat);
        assert!(
            rd.lines().any(|l| {
                l.contains("template  'td' -> (unresolved)")
                    && l.contains("found=W<int>::td@1:45")
                    && l.contains("naming=W<int>@1:26")
            }),
            "{compat}: missing found=/naming= on array_obj:\n{rd}"
        );
    }
}
