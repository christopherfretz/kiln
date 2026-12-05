//! The mangling of reflection template arguments across translation
//! units (spec/reflection.md §8.3, WP-501, WP-879): the per-kind encoding
//! table in both forms (`-fkiln-reflection-mangling=kiln|gcc`), a two-TU
//! program whose reflection-keyed entities link to one definition each in
//! either form, and link compatibility with g++-16 (skipped without
//! `KILN_GCC`), including signatures with a dependent reflected
//! template-id (WP-1250). Reflections
//! are kiln and GCC only (clang has no `^^`), so these read the IR and the
//! objects directly instead of comparing with an oracle.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use scratch::scratch;

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// `tests/support`, for the `std::meta` declarations `kiln_meta.h` makes.
fn support() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/support").display().to_string()
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

fn run(cmd: &mut Command) -> Output {
    let o = cmd.output().unwrap();
    assert!(o.status.success(), "{cmd:?}: {}", String::from_utf8_lossy(&o.stderr));
    o
}

fn kiln(dir: &Path, args: &[&str]) -> Output {
    let i = format!("-I{}", support());
    run(Command::new(kilnpp()).args(["-std=c++26", "-freflection", &i]).args(args).current_dir(dir))
}

/// `(name, nm letter)` for every symbol `nm` lists in `obj`.
fn nm(dir: &Path, obj: &str) -> Vec<(String, String)> {
    let o = run(Command::new("nm").arg(obj).current_dir(dir));
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace().rev();
            let name = w.next()?;
            Some((name.to_owned(), w.next()?.to_owned()))
        })
        .collect()
}

/// Every kind of reflection GCC 16.1 spells ([meta.reflection]), as
/// `(kind letters, operand, kiln form, gcc form)`: the template argument
/// of `f<operand>` between `_Z1fIL` and `EEiv`. The gcc column is
/// byte-identical to g++-16 (`-std=c++26 -freflection`, `<meta>`).
const KINDS: &[(&str, &str, &str, &str)] = &[
    ("nu", "info{}", "u6__infonu", "Dmnu"),
    ("ty", "^^int", "u6__infotyi", "Dmtyi"),
    ("ty", "^^const int*", "u6__infotyPKi", "DmtyPKi"),
    ("ty", "^^TT<int>", "u6__infoty2TTIiE", "Dmty2TTIiE"),
    ("ta", "^^I", "u6__infota1I_i", "Dmta1I_i"),
    ("ta", "^^ns::A", "u6__infota2ns1A_NS1_1SE", "Dmta2ns1A_NS0_1SE"),
    ("ns", "^^ns", "u6__infons2ns", "Dmns2ns"),
    ("gs", "^^::", "u6__infogs", "Dmgs"),
    ("na", "^^na", "u6__infona2na", "Dmna2na"),
    ("vr", "^^var", "u6__infovr3var", "Dmvr3var"),
    ("vr", "^^S::sm", "u6__infovrN1S2smE", "DmvrN1S2smE"),
    ("fn", "^^g", "u6__infofn1gv", "Dmfn1gv"),
    ("fn", "^^S::mf", "u6__infofnN1S2mfEv", "DmfnN1S2mfEv"),
    ("fnC4", "ctor_of(^^ns::S)", "u6__infofnN2ns1SC4Ev", "DmfnN2ns1SC4Ev"),
    ("fnD4", "dtor_of(^^ns::S)", "u6__infofnN2ns1SD4Ev", "DmfnN2ns1SD4Ev"),
    ("dm", "^^S::dm", "u6__infodm1S2dm", "Dmdm1S2dm"),
    ("dm", "^^ns::S::u1", "u6__infodm2ns1S2u1", "Dmdm2ns1S2u1"),
    (
        "dm",
        "nonstatic_data_members_of(^^ns::S, access_context::unchecked())[1]",
        "u6__infodm2ns1S1b",
        "Dmdm2ns1S1b",
    ),
    ("en", "^^S::e1", "u6__infoen1S1E2e1", "Dmen1S1E2e1"),
    ("en", "^^EC::b", "u6__infoen2EC1b", "Dmen2EC1b"),
    ("ct", "^^TT", "u6__infoct2TT", "Dmct2TT"),
    ("ft", "^^tf", "u6__infoft2tf", "Dmft2tf"),
    ("vt", "^^tv", "u6__infovt2tv", "Dmvt2tv"),
    ("at", "^^TA", "u6__infoat2TA", "Dmat2TA"),
    ("co", "^^C", "u6__infoco1C", "Dmco1C"),
    ("sb", "^^sb2", "u6__infosb3sb2", "Dmsb3sb2"),
    ("pa", "parameters_of(^^pfn)[1]", "u6__infopa0_3pfnid", "Dmpa0_3pfnid"),
    ("ba", "bases_of(^^D2, access_context::unchecked())[1]", "u6__infoba0_2D2", "Dmba0_2D2"),
    ("vl", "reflect_constant(42)", "u6__infovlLi42E", "DmvlLi42E"),
    ("vl", "reflect_constant('c')", "u6__infovlLc99E", "DmvlLc99E"),
    ("vl", "reflect_constant(true)", "u6__infovlLb1E", "DmvlLb1E"),
    ("vl", "reflect_constant(EC::a)", "u6__infovlL2EC0E", "DmvlL2EC0E"),
    ("vl", "reflect_constant(nullptr)", "u6__infovlLDnE", "DmvlLDnE"),
    (
        "vl",
        "reflect_constant(Lit{3})",
        "u6__infoobL_Z17_ZTAXtl3LitLi3EEEE",
        "DmobL_Z17_ZTAXtl3LitLi3EEEE",
    ),
    ("vl", "reflect_constant(&arr[1])", "u6__infovladixL_Z3arrELl1E", "DmvladixL_Z3arrELl1E"),
    ("vl", "reflect_constant(^^int)", "u6__infovlLS0_tyiE", "DmvlLDmtyiE"),
    ("ob", "reflect_object(var)", "u6__infoobL_Z3varE", "DmobL_Z3varE"),
    ("ob", "reflect_object(arr[1])", "u6__infoobixL_Z3arrELl1E", "DmobixL_Z3arrELl1E"),
    (
        "vr",
        "reflect_constant_array(carr)",
        "u6__infovr24_ZTAXtlA2_KiLi10ELi20EEE",
        "Dmvr24_ZTAXtlA2_KiLi10ELi20EEE",
    ),
    (
        "vr",
        "reflect_constant_array(clit)",
        "u6__infovr35_ZTAXtlA2_K3LittlS_Li1EEtlS_Li2EEEE",
        "Dmvr35_ZTAXtlA2_K3LittlS_Li1EEtlS_Li2EEEE",
    ),
    (
        "vr",
        "reflect_constant_string(\"alpha\")",
        "u6__infovr47_ZTAXtlA6_KcLS_97ELS_108ELS_112ELS_104ELS_97EEE",
        "Dmvr47_ZTAXtlA6_KcLS_97ELS_108ELS_112ELS_104ELS_97EEE",
    ),
    ("vr", "reflect_constant_string(\"\")", "u6__infovr14_ZTAXtlA1_KcEE", "Dmvr14_ZTAXtlA1_KcEE"),
    (
        "vr",
        "reflect_constant_string(u8\"hi\")",
        "u6__infovr29_ZTAXtlA3_KDuLS_104ELS_105EEE",
        "Dmvr29_ZTAXtlA3_KDuLS_104ELS_105EEE",
    ),
    (
        "vr",
        "reflect_constant_array(sc_nul)",
        "u6__infovr20_ZTAXtlA2_KaLS_97EEE",
        "Dmvr20_ZTAXtlA2_KaLS_97EEE",
    ),
    (
        "vr",
        "reflect_constant_array(sc_neg)",
        "u6__infovr21_ZTAXtlA2_KaLS_255EEE",
        "Dmvr21_ZTAXtlA2_KaLS_255EEE",
    ),
    (
        "vr",
        "reflect_constant_array(uc_hi)",
        "u6__infovr21_ZTAXtlA2_KhLS_200EEE",
        "Dmvr21_ZTAXtlA2_KhLS_200EEE",
    ),
    (
        "vr",
        "reflect_constant_array(c_neg)",
        "u6__infovr21_ZTAXtlA2_KcLS_255EEE",
        "Dmvr21_ZTAXtlA2_KcLS_255EEE",
    ),
    (
        "vr",
        "reflect_constant_array(wc_nul)",
        "u6__infovr37_ZTAXtlA1_K5WrapCtlS_tlA2_cLc255EEEEE",
        "Dmvr37_ZTAXtlA1_K5WrapCtlS_tlA2_cLc255EEEEE",
    ),
    (
        "vr",
        "reflect_constant_array(wc_nonul)",
        "u6__infovr43_ZTAXtlA1_K5WrapCtlS_tlA2_cLc255ELc254EEEEE",
        "Dmvr43_ZTAXtlA1_K5WrapCtlS_tlA2_cLc255ELc254EEEEE",
    ),
    (
        "vr",
        "reflect_constant_array(wsc_nul)",
        "u6__infovr38_ZTAXtlA1_K6WrapSCtlS_tlA2_aLa255EEEEE",
        "Dmvr38_ZTAXtlA1_K6WrapSCtlS_tlA2_aLa255EEEEE",
    ),
    (
        "vr",
        "reflect_constant_array(wsc_nonul)",
        "u6__infovr44_ZTAXtlA1_K6WrapSCtlS_tlA2_aLa255ELa254EEEEE",
        "Dmvr44_ZTAXtlA1_K6WrapSCtlS_tlA2_aLa255ELa254EEEEE",
    ),
    (
        "vr",
        "reflect_constant_array(wcsc_nul)",
        "u6__infovr47_ZTAXtlA1_K11WrapConstSCtlS_tlA2_KaLS2_255EEEEE",
        "Dmvr47_ZTAXtlA1_K11WrapConstSCtlS_tlA2_KaLS2_255EEEEE",
    ),
    (
        "vr",
        "reflect_constant_array(ws_neg)",
        "u6__infovr29_ZTAXtlA1_K5WrapStlS_Lan1EEEE",
        "Dmvr29_ZTAXtlA1_K5WrapStlS_Lan1EEEE",
    ),
    ("ds", "data_member_spec(^^int, {.name = \"x\"})", "u6__infodsi_1x___", "Dmdsi_1x___"),
    ("ds", "data_member_spec(^^int, {.bit_width = 3})", "u6__infodsi___3_", "Dmdsi___3_"),
    ("an", "annotations_of(^^Ann)[0]", "u6__infoan_", "Dman_"),
];

const KINDS_DECLS: &str = r"using namespace std::meta;
template <info R> int f() { return 0; }
struct S { int dm; static int sm; int mf(); enum E { e1 }; };
int S::sm = 0;
enum class EC { a, b };
using I = int;
int var;
int g() { return 0; }
namespace ns {
struct S { int dm; int : 3; int b : 2; union { int u1; }; S(); ~S(); };
using A = S;
}
namespace na = ns;
template <class T> struct TT {};
template <class T> int tf(T);
template <class T> int tv = 0;
template <class T> concept C = true;
template <class T> using TA = T*;
struct B1 {}; struct B2 {}; struct D2 : B1, B2 {};
int pfn(int p0, double p1);
struct [[=1]] Ann {};
struct Lit { int a; };
int arr[2] = {1, 2};
constexpr int carr[2] = {10, 20};
constexpr Lit clit[2] = {{1}, {2}};
constexpr signed char sc_nul[2] = {97, 0};
constexpr signed char sc_neg[2] = {-1, 0};
constexpr unsigned char uc_hi[2] = {200, 0};
constexpr char c_neg[2] = {(char)-1, 0};
struct WrapC { char a[2]; };
struct WrapSC { signed char a[2]; };
struct WrapConstSC { const signed char a[2]; };
struct WrapS { signed char x; };
constexpr WrapC wc_nul[1] = {{{(char)-1, 0}}};
constexpr WrapC wc_nonul[1] = {{{(char)-1, (char)-2}}};
constexpr WrapSC wsc_nul[1] = {{{-1, 0}}};
constexpr WrapSC wsc_nonul[1] = {{{-1, -2}}};
constexpr WrapConstSC wcsc_nul[1] = {{{-1, 0}}};
constexpr WrapS ws_neg[1] = {{-1}};
auto [sb1, sb2] = arr;
consteval info ctor_of(info c) {
  for (info m : members_of(c, access_context::unchecked())) if (is_constructor(m)) return m;
  return {};
}
consteval info dtor_of(info c) {
  for (info m : members_of(c, access_context::unchecked())) if (is_destructor(m)) return m;
  return {};
}
";

/// The `f<…>` symbols `@table` points at, in order.
fn table(ll: &str) -> Vec<String> {
    let t = ll.lines().find(|l| l.starts_with("@table = ")).expect("@table");
    t.split('@')
        .skip(2)
        .map(|s| s.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect())
        .collect()
}

/// [temp.type]/2, [basic.link] P2996R13: every reflection kind has one
/// spelling per form, distinct reflections are distinct symbols, and
/// every specialization keyed on a reflection of an entity with linkage
/// is a `linkonce_odr` definition (one per program); an annotation's is
/// internal.
#[test]
fn per_kind_table() {
    let d = scratch("kinds");
    let mut src = String::from("#include \"kiln_meta_queries.h\"\n");
    src.push_str(KINDS_DECLS);
    src.push_str("int (*table[])() = {\n");
    for (_, e, _, _) in KINDS {
        let _ = writeln!(src, "  &f<{e}>,");
    }
    src.push_str("};\n");
    std::fs::write(d.join("k.cpp"), &src).unwrap();
    // No flag is the gcc form (the default, WP-909).
    for (mode, col) in [("kiln", 2), ("gcc", 3), ("default", 3)] {
        let flag = format!("-fkiln-reflection-mangling={mode}");
        let mut args = vec!["-S", "-emit-llvm", "-o", "k.ll", "k.cpp"];
        if mode != "default" {
            args.insert(0, &flag);
        }
        kiln(&d, &args);
        let ll = std::fs::read_to_string(d.join("k.ll")).unwrap();
        let got = table(&ll);
        assert_eq!(got.len(), KINDS.len(), "{mode}");
        for (row, g) in KINDS.iter().zip(&got) {
            let want = if col == 2 { row.2 } else { row.3 };
            assert_eq!(g, &format!("_Z1fIL{want}EEiv"), "{mode}: {} f<{}>", row.0, row.1);
            // An annotation's index is TU-local, so its specializations
            // are internal (spec/reflection.md §8.3 "Linkage").
            let link = if row.0 == "an" { "internal" } else { "linkonce_odr" };
            assert!(
                ll.lines().any(|l| l.starts_with(&format!("define {link} "))
                    && l.contains(&format!(" @{g}() "))),
                "{mode}: {g} is not {link}"
            );
        }
        assert_eq!(got.iter().collect::<BTreeSet<_>>().len(), got.len(), "{mode}: distinct");
    }
    let _ = std::fs::remove_dir_all(&d);
}

const COMMON: &str = r#"#include <typeinfo>
#include "kiln_meta.h"
using namespace std::meta;
struct S { int dm; };
using Alias = int;
namespace ns { inline int nv = 0; }
inline int func() { return 0; }
template <info R> struct T { static int count; };
template <info R> int T<R>::count = 0;
template <info R> int* f() { static int n; return &n; }
template <info R> int cnt() { return ++T<R>::count; }
struct Seen { void* p[7]; const std::type_info* ti; int c; };
Seen seen_a();
Seen seen_b();
#define SEEN(c) Seen{{&T<^^int>::count, f<^^int>(), f<^^Alias>(), f<^^ns::nv>(), \
    f<^^S::dm>(), f<^^func>(), (void*)&cnt<^^S>}, &typeid(T<^^Alias>), c}
"#;

/// [basic.def.odr]/15, [temp.type]/2 P2996R13: two translation units
/// that name the same reflection-keyed specializations get one entity
/// each (equal addresses, one `typeid`, one shared static counter), and
/// the objects carry them as weak (`W`/`V`), never TU-local. Run in the
/// default (gcc, `LDm…`) form and in the kiln (`Lu6__info…`) form.
#[test]
fn two_translation_units_link() {
    if !(have("clang++-19") && have("nm")) {
        eprintln!("skipping: clang++-19 / nm not found");
        return;
    }
    for (flag, info) in [(None, "Dm"), (Some("-fkiln-reflection-mangling=kiln"), "u6__info")] {
        two_tu(flag, info);
    }
}

fn two_tu(flag: Option<&str>, info: &str) {
    let d = scratch(&format!("two-tu-{info}"));
    std::fs::write(d.join("common.h"), COMMON).unwrap();
    std::fs::write(
        d.join("a.cpp"),
        r#"#include "common.h"
#include <cstdio>
Seen seen_a() { return SEEN(cnt<^^S>()); }
int main() {
  Seen a = seen_a(), b = seen_b();
  int same = 0;
  for (int i = 0; i < 7; ++i) same += a.p[i] == b.p[i];
  std::printf("%d %d %d %d\n", same, a.ti == b.ti, *a.ti == *b.ti, a.c + b.c);
}
"#,
    )
    .unwrap();
    std::fs::write(
        d.join("b.cpp"),
        "#include \"common.h\"\nSeen seen_b() { return SEEN(cnt<^^S>()); }\n",
    )
    .unwrap();
    for tu in ["a.cpp", "b.cpp"] {
        let mut args: Vec<&str> = flag.into_iter().collect();
        args.extend(["-c", tu]);
        kiln(&d, &args);
    }
    run(Command::new(kilnpp()).args(["a.o", "b.o", "-o", "prog"]).current_dir(&d));
    let o = run(&mut Command::new(d.join("prog")));
    // Seven equal addresses, one type_info, and the counter reached 1
    // then 2 (1 + 2 = 3).
    assert_eq!(String::from_utf8_lossy(&o.stdout), "7 1 1 3\n");
    for obj in ["a.o", "b.o"] {
        let lit = format!("IL{info}");
        let syms: Vec<_> = nm(&d, obj).into_iter().filter(|(n, _)| n.contains(&lit)).collect();
        let names: BTreeSet<_> = syms.iter().map(|(n, _)| n.as_str()).collect();
        for want in [
            "_ZN1TILu6__infotyiEE5countE",
            "_Z1fILu6__infotyiEEPiv",
            "_Z1fILu6__infota5Alias_iEEPiv",
            "_Z1fILu6__infovrN2ns2nvEEEPiv",
            "_Z1fILu6__infodm1S2dmEEPiv",
            "_Z1fILu6__infofn4funcvEEPiv",
            "_Z3cntILu6__infoty1SEEiv",
            "_ZTI1TILu6__infota5Alias_iEE",
        ] {
            let want = want.replace("u6__info", info);
            assert!(names.contains(want.as_str()), "{obj}: {want} missing from {syms:?}");
        }
        for (n, l) in &syms {
            assert!(matches!(l.as_str(), "W" | "V" | "U"), "{obj}: {n} is {l}, not weak");
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The specializations both compilers emit for one source, named without
/// the library (`decltype(^^int)` is the info type).
const COMPAT: &str = r"using info = decltype(^^int);
template <info R> int f() { return 0; }
template <info A, info B> int two() { return 0; }
template <info R> struct K { static int c; };
template <info R> int K<R>::c = 0;
template <class T> int dep(K<^^T>* = nullptr) { return 0; }
struct S { int dm; static int sm; int mf(); enum E { e1 }; S(); };
enum class EC { a, b };
using I = int;
int var;
int g() { return 0; }
namespace ns { int x; namespace inner { struct Q {}; } }
namespace na = ns;
template <class T> struct TT {};
template <class T> int tf(T);
template <class T> int tv = 0;
template <class T> concept C = true;
template <class T> using TA = T*;
int use() {
  return f<^^int>() + f<^^I>() + f<^^var>() + f<^^g>() + f<^^S::dm>() + f<^^S::sm>() + f<^^S::mf>()
       + f<^^S::e1>() + f<^^EC::b>() + f<^^ns>() + f<^^::>() + f<^^na>() + f<^^ns::inner::Q>()
       + f<^^TT>() + f<^^tf>() + f<^^tv>() + f<^^C>() + f<^^TA>() + f<info{}>() + f<^^TT<int>>()
       + f<^^ns::x>() + f<^^const int*>() + two<^^S, ^^S>() + two<^^S::dm, ^^S>() + K<^^int>::c
       + dep<int>() + dep<S>();
}
";

/// GCC link compatibility (spec/reflection.md §8.3): in the default
/// form (`-fkiln-reflection-mangling=gcc`, WP-909), kiln names every
/// reflection-keyed symbol exactly as g++-16 does. Skipped unless `KILN_GCC` names g++-16.
#[test]
fn gcc_link_compat() {
    let Some(gcc) = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty()) else {
        eprintln!("skipping: KILN_GCC is not set");
        return;
    };
    if !(have("clang++-19") && have("nm")) {
        eprintln!("skipping: clang++-19 / nm not found");
        return;
    }
    let d = scratch("gcc");
    std::fs::write(d.join("t.cpp"), COMPAT).unwrap();
    kiln(&d, &["-c", "t.cpp", "-o", "k.o"]);
    run(Command::new(&gcc)
        .args(["-std=c++26", "-freflection", "-c", "t.cpp", "-o", "g.o"])
        .current_dir(&d));
    let names = |obj| -> BTreeSet<String> {
        nm(&d, obj).into_iter().map(|(n, _)| n).filter(|n| n.contains("Dm")).collect()
    };
    let (k, g) = (names("k.o"), names("g.o"));
    assert!(g.len() >= 25, "{g:?}");
    assert_eq!(k, g);
    let _ = std::fs::remove_dir_all(&d);
}

/// Signatures holding a dependent reflect-expression of an alias or a
/// variable template-id (spec/abi.md §8.14, WP-1250), in the three
/// mangled contexts; `DEF` defines them, `CALL` only declares them.
const TEMPLATE_ID_SIGS: &str = r"using info = decltype(^^int);
template <info R> struct K {};
template <class T> struct TT {};
template <class T> using AT = TT<T*>;
template <class T> constexpr int vt = 0;
#ifdef DEF
#define BODY(v) { return v; }
#define DBODY { return {}; }
#else
#define BODY(v) ;
#define DBODY ;
#endif
template <class T> auto d_at(T) -> decltype(K<^^AT<T>>{}) DBODY
template <class T> auto d_vt(T) -> decltype(K<^^vt<T>>{}) DBODY
template <class T> int p_at(T, K<^^AT<T>>) BODY(1)
template <class T> int p_vt(T, K<^^vt<T>>) BODY(2)
template <class T> requires(^^AT<T> != ^^int) int q_at(T) BODY(4)
template <class T> requires(^^vt<T> != ^^int) int q_vt(T) BODY(8)
template <class T> int p_ta(T, K<^^AT<T>>) BODY(16)
template <class T> int p_ta(T, K<^^TT<T*>>) BODY(32)
#ifdef DEF
template K<^^AT<int>> d_at(int);
template K<^^vt<int>> d_vt(int);
template int p_at(int, K<^^AT<int>>);
template int p_vt(int, K<^^vt<int>>);
template int q_at(int);
template int q_vt(int);
template int p_ta(int, K<^^AT<int>>);
template int p_ta(int, K<^^TT<int*>>);
#else
int main() {
  d_at(1);
  d_vt(1);
  return p_at(1, K<^^AT<int>>{}) + p_vt(1, K<^^vt<int>>{}) + q_at(1) + q_vt(1)
       + p_ta(1, K<^^AT<int>>{}) + p_ta(1, K<^^TT<int*>>{});
}
#endif
";

/// A kiln object links against a g++-16 one through signatures with a
/// dependent reflected alias or variable template-id (spec/abi.md §8.14,
/// [temp.over.link]/5, WP-1250): kiln defines and explicitly instantiates
/// them under the default `-fkiln-reflection-mangling=gcc`, g++-16
/// compiles the caller, and the program runs and returns the sum of
/// every call; both compilers' definitions also carry the same symbols.
/// Skipped unless `KILN_GCC` names g++-16.
#[test]
fn gcc_dependent_template_id_link() {
    let Some(gcc) = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty()) else {
        eprintln!("skipping: KILN_GCC is not set");
        return;
    };
    if !have("nm") {
        eprintln!("skipping: nm not found");
        return;
    }
    let d = scratch("tid");
    std::fs::write(d.join("t.cpp"), TEMPLATE_ID_SIGS).unwrap();
    kiln(&d, &["-DDEF", "-c", "t.cpp", "-o", "k.o"]);
    let gcc_cmd = || {
        let mut c = Command::new(&gcc);
        c.args(["-std=c++26", "-freflection"]).current_dir(&d);
        c
    };
    run(gcc_cmd().args(["-DDEF", "-c", "t.cpp", "-o", "g.o"]));
    run(gcc_cmd().args(["-c", "t.cpp", "-o", "call.o"]));
    let defined = |obj| -> BTreeSet<String> {
        nm(&d, obj)
            .into_iter()
            .filter(|(n, l)| l == "W" && n.contains("Dm") && !n.ends_with("IiEiT_"))
            .map(|(n, _)| n)
            .collect()
    };
    let (k, g) = (defined("k.o"), defined("g.o"));
    assert_eq!(k.len(), 8, "{k:?}");
    assert_eq!(k, g);
    run(gcc_cmd().args(["call.o", "k.o", "-o", "a.out"]));
    let st = Command::new(d.join("a.out")).status().unwrap();
    assert_eq!(st.code(), Some(63));
    let _ = std::fs::remove_dir_all(&d);
}

/// Signatures holding a dependent reflect-expression of an alias
/// template-id whose parameter appears in a non-deduced context of the
/// defining-type-id ([temp.deduct.type]/5; spec/abi.md §8.14, WP-1260):
/// a qualifier, partly dependent arguments, nested aliases, a non-type
/// parameter and a decltype. `DEF` defines them, `CALL` only declares them.
const NONDEDUCED_ALIAS_SIGS: &str = r"using info = decltype(^^int);
template <info R> struct K {};
template <class T> struct TT {};
template <class T, class U> struct TT2 {};
template <class T> struct RC { using type = T; };
template <class T> struct RC<const T> { using type = T; };
template <class T, class U> struct RC2 { using type = T; };
template <int N> struct RN { using type = int; };
template <class T> using D = typename RC<T>::type;
template <class T, class U> using D2 = typename RC2<T, U>::type;
template <class T, class U> using DP = TT2<typename RC<T>::type, U>;
template <class T> using AT = TT<T*>;
template <class T> using N1 = D<AT<T>>;
template <class T> using N2 = AT<D<T>>;
template <class T> using N3 = D<D<T>>;
template <int N> using DN = typename RN<N>::type;
template <class T> using DT = decltype(T{});
template <class T> using NDS = decltype(sizeof(T));
#ifdef DEF
#define BODY { return 1; }
#define DBODY { return {}; }
#else
#define BODY ;
#define DBODY ;
#endif
template <class T> auto d_d(T) -> decltype(K<^^D<T>>{}) DBODY
template <class T> int p_d(T, K<^^D<T>>) BODY
template <class T> int p_dptr(T, K<^^D<T*>>) BODY
template <class T> requires(^^D<T> != ^^int) int q_d(T) BODY
template <class T> int p_d2a(T, K<^^D2<T, int>>) BODY
template <class T> int p_d2b(T, K<^^D2<int, T>>) BODY
template <class T> int p_dpa(T, K<^^DP<T, int>>) BODY
template <class T> int p_dpb(T, K<^^DP<int, T>>) BODY
template <class T> int p_n1(T, K<^^N1<T>>) BODY
template <class T> int p_n2(T, K<^^N2<T>>) BODY
template <class T> int p_n3(T, K<^^N3<T>>) BODY
template <int N> int p_dn(K<^^DN<N>>) BODY
template <class T> int p_dt(T, K<^^DT<T>>) BODY
template <class T> int p_nds(T, K<^^NDS<T>>) BODY
#ifdef DEF
template K<^^D<int>> d_d(int);
template int p_d(int, K<^^D<int>>);
template int p_dptr(int, K<^^D<int*>>);
template int q_d(int);
template int p_d2a(int, K<^^D2<int, int>>);
template int p_d2b(int, K<^^D2<int, int>>);
template int p_dpa(int, K<^^DP<int, int>>);
template int p_dpb(int, K<^^DP<int, int>>);
template int p_n1(int, K<^^N1<int>>);
template int p_n2(int, K<^^N2<int>>);
template int p_n3(int, K<^^N3<int>>);
template int p_dn<3>(K<^^DN<3>>);
template int p_dt(int, K<^^DT<int>>);
template int p_nds(int, K<^^NDS<int>>);
#else
int main() {
  d_d(1);
  return p_d(1, K<^^D<int>>{}) + p_dptr(1, K<^^D<int*>>{}) + q_d(1)
       + p_d2a(1, K<^^D2<int, int>>{}) + p_d2b(1, K<^^D2<int, int>>{})
       + p_dpa(1, K<^^DP<int, int>>{}) + p_dpb(1, K<^^DP<int, int>>{})
       + p_n1(1, K<^^N1<int>>{}) + p_n2(1, K<^^N2<int>>{})
       + p_n3(1, K<^^N3<int>>{}) + p_dn<3>(K<^^DN<3>>{})
       + p_dt(1, K<^^DT<int>>{}) + p_nds(1, K<^^NDS<int>>{});
}
#endif
";

/// A kiln object links against a g++-16 one through signatures with a
/// dependent reflected alias template-id whose parameter is in a
/// non-deduced context (spec/abi.md §8.14, [temp.over.link]/5,
/// [temp.deduct.type]/5, WP-1260): kiln writes g++-16's
/// `ta1D_N2RCIS0_E4typeE` under the default `-fkiln-reflection-mangling=gcc`,
/// so g++-16's caller links against kiln's definitions and the program
/// returns the number of calls; both compilers' definitions also carry
/// the same symbols. Skipped unless `KILN_GCC` names g++-16.
#[test]
fn gcc_nondeduced_alias_link() {
    let Some(gcc) = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty()) else {
        eprintln!("skipping: KILN_GCC is not set");
        return;
    };
    if !have("nm") {
        eprintln!("skipping: nm not found");
        return;
    }
    let d = scratch("ndal");
    std::fs::write(d.join("t.cpp"), NONDEDUCED_ALIAS_SIGS).unwrap();
    kiln(&d, &["-DDEF", "-c", "t.cpp", "-o", "k.o"]);
    let gcc_cmd = || {
        let mut c = Command::new(&gcc);
        c.args(["-std=c++26", "-freflection"]).current_dir(&d);
        c
    };
    run(gcc_cmd().args(["-DDEF", "-c", "t.cpp", "-o", "g.o"]));
    run(gcc_cmd().args(["-c", "t.cpp", "-o", "call.o"]));
    // `_Z3q_dIiEiT_` is g++-16's unconstrained compat alias (not
    // reflection-specific, spec/abi.md §8.14); it has no `Dm`.
    let defined = |obj| -> BTreeSet<String> {
        nm(&d, obj)
            .into_iter()
            .filter(|(n, l)| l == "W" && n.contains("Dm"))
            .map(|(n, _)| n)
            .collect()
    };
    let (k, g) = (defined("k.o"), defined("g.o"));
    assert_eq!(k.len(), 14, "{k:?}");
    assert_eq!(k, g);
    run(gcc_cmd().args(["call.o", "k.o", "-o", "a.out"]));
    let st = Command::new(d.join("a.out")).status().unwrap();
    assert_eq!(st.code(), Some(13));
    let _ = std::fs::remove_dir_all(&d);
}

const CONST_ARRAY_GCC_COMPAT: &str = r#"#include <array>
#include <meta>
#include <span>
struct S { int x; int y; };
struct WrapC { char a[2]; };
struct WrapSC { signed char a[2]; };
struct WrapConstSC { const signed char a[2]; };
struct WrapS { signed char x; };
struct WrapCS { char x; };
constexpr int a1[] = {10, 20};
constexpr S s1[] = {{1, 2}, {3, 4}};
constexpr int a2d[2][2] = {{1, 2}, {3, 4}};
constexpr signed char sc_nul[] = {97, 0};
constexpr signed char sc_neg[] = {-1, 0};
constexpr unsigned char uc_hi[] = {200, 0};
constexpr char c_neg[] = {(char)-1, 0};
constexpr WrapC wc_nul[] = {{{(char)-1, 0}}};
constexpr WrapC wc_nonul[] = {{{(char)-1, (char)-2}}};
constexpr WrapSC wsc_nul[] = {{{-1, 0}}};
constexpr WrapSC wsc_nonul[] = {{{-1, -2}}};
constexpr WrapConstSC wcsc_nul[] = {{{-1, 0}}};
constexpr WrapS ws_neg[] = {{-1}};
constexpr WrapCS wcs_neg[] = {{(char)-1}};
template <std::meta::info R> int fi() { return 1; }
const int* get_arr();
const char* get_str();
const S* get_s();
const signed char* get_sc();
const unsigned char* get_uc();
const WrapC* get_wc_nul();
const WrapC* get_wc_nonul();
const WrapSC* get_wsc_nul();
const WrapSC* get_wsc_nonul();
const WrapConstSC* get_wcsc_nul();
const WrapS* get_ws_neg();
const WrapCS* get_wcs_neg();
int call_fi();
#ifdef KILN_TU
const int* get_arr() { return std::define_static_array(a1).data(); }
const char* get_str() { return std::define_static_string("alpha"); }
const S* get_s() { return std::define_static_array(s1).data(); }
const signed char* get_sc() { return std::define_static_array(sc_neg).data(); }
const unsigned char* get_uc() { return std::define_static_array(uc_hi).data(); }
const WrapC* get_wc_nul() { return std::define_static_array(wc_nul).data(); }
const WrapC* get_wc_nonul() { return std::define_static_array(wc_nonul).data(); }
const WrapSC* get_wsc_nul() { return std::define_static_array(wsc_nul).data(); }
const WrapSC* get_wsc_nonul() { return std::define_static_array(wsc_nonul).data(); }
const WrapConstSC* get_wcsc_nul() { return std::define_static_array(wcsc_nul).data(); }
const WrapS* get_ws_neg() { return std::define_static_array(ws_neg).data(); }
const WrapCS* get_wcs_neg() { return std::define_static_array(wcs_neg).data(); }
int call_fi() {
  return fi<std::meta::reflect_constant_array(a1)>()
       + fi<std::meta::reflect_constant_array(s1)>()
       + fi<std::meta::reflect_constant_array(a2d)>()
       + fi<std::meta::reflect_constant_array(std::span<const int>{})>()
       + fi<std::meta::reflect_constant_string("alpha")>()
       + fi<std::meta::reflect_constant_string("")>()
       + fi<std::meta::reflect_constant_string(u8"hi")>()
       + fi<std::meta::reflect_constant_array(sc_nul)>()
       + fi<std::meta::reflect_constant_array(sc_neg)>()
       + fi<std::meta::reflect_constant_array(uc_hi)>()
       + fi<std::meta::reflect_constant_array(c_neg)>()
       + fi<std::meta::reflect_constant_array(wc_nul)>()
       + fi<std::meta::reflect_constant_array(wc_nonul)>()
       + fi<std::meta::reflect_constant_array(wsc_nul)>()
       + fi<std::meta::reflect_constant_array(wsc_nonul)>()
       + fi<std::meta::reflect_constant_array(wcsc_nul)>()
       + fi<std::meta::reflect_constant_array(ws_neg)>()
       + fi<std::meta::reflect_constant_array(wcs_neg)>();
}
#else
int main() {
  const int* p = std::define_static_array(a1).data();
  const char* s = std::define_static_string("alpha");
  const S* ps = std::define_static_array(s1).data();
  const signed char* psc = std::define_static_array(sc_neg).data();
  const unsigned char* puc = std::define_static_array(uc_hi).data();
  const WrapC* pwc = std::define_static_array(wc_nul).data();
  const WrapC* pwc2 = std::define_static_array(wc_nonul).data();
  const WrapSC* pwsc = std::define_static_array(wsc_nul).data();
  const WrapSC* pwsc2 = std::define_static_array(wsc_nonul).data();
  const WrapConstSC* pwcsc = std::define_static_array(wcsc_nul).data();
  const WrapS* pws = std::define_static_array(ws_neg).data();
  const WrapCS* pwcs = std::define_static_array(wcs_neg).data();
  int ok = (p == get_arr()) && (s == get_str()) && (ps == get_s())
        && (psc == get_sc()) && (puc == get_uc())
        && (pwc == get_wc_nul()) && (pwc2 == get_wc_nonul())
        && (pwsc == get_wsc_nul()) && (pwsc2 == get_wsc_nonul())
        && (pwcsc == get_wcsc_nul()) && (pws == get_ws_neg())
        && (pwcs == get_wcs_neg()) && (call_fi() == 18);
  return ok ? 0 : 1;
}
#endif
"#;

/// GCC 16.1 link compatibility for P3491R3 `reflect_constant_array`,
/// `reflect_constant_string`, `define_static_array`, and `define_static_string`
/// (spec/reflection.md §8.3, spec/abi.md, WP-4293, WP-4355, WP-4398): both
/// `LDmvr<len>_ZTA...E` reflection literals and `@_ZTA...` COMDAT globals match
/// g++-16 byte-for-byte under default, `-fsigned-char`, and `-funsigned-char`,
/// so a kiln TU and a g++-16 TU link together and observe identical runtime
/// addresses. Skipped unless `KILN_GCC` names g++-16.
#[test]
fn gcc_constant_array_and_string_link() {
    let Some(gcc) = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty()) else {
        eprintln!("skipping: KILN_GCC is not set");
        return;
    };
    if !have("nm") {
        eprintln!("skipping: nm not found");
        return;
    }
    let Some(toolchain) = gcc_toolchain_of(Path::new(&gcc)) else {
        eprintln!("skipping: cannot derive --gcc-toolchain from KILN_GCC={gcc:?}");
        return;
    };
    let tc_arg = format!("--gcc-toolchain={}", toolchain.display());
    for (tag, extra) in [
        ("default", &[][..]),
        ("signed-char", &["-fsigned-char"][..]),
        ("unsigned-char", &["-funsigned-char"][..]),
    ] {
        let d = scratch(&format!("const-arr-gcc-{tag}"));
        std::fs::write(d.join("t.cpp"), CONST_ARRAY_GCC_COMPAT).unwrap();
        run(Command::new(kilnpp())
            .args(["-std=c++26", "-freflection", &tc_arg])
            .args(extra)
            .args(["-DKILN_TU", "-c", "t.cpp", "-o", "k.o"])
            .current_dir(&d));
        let gcc_cmd = || {
            let mut c = Command::new(&gcc);
            c.args(["-std=c++26", "-freflection"]).args(extra).current_dir(&d);
            c
        };
        run(gcc_cmd().args(["-DKILN_TU", "-c", "t.cpp", "-o", "g.o"]));
        run(gcc_cmd().args(["-c", "t.cpp", "-o", "main.o"]));
        let syms = |obj| -> BTreeSet<String> {
            nm(&d, obj)
                .into_iter()
                .filter(|(n, _)| n.starts_with("_Z2fiILDm") || n.starts_with("_ZTA"))
                .map(|(n, _)| n)
                .collect()
        };
        let (k, g) = (syms("k.o"), syms("g.o"));
        assert_eq!(k.len(), 30, "{tag}: expected 18 fi<> + 12 _ZTA globals: {k:?}");
        assert_eq!(k, g, "{tag}: symbol mismatch vs g++-16");
        run(gcc_cmd().args(["main.o", "k.o", "-o", "a.out"]));
        let st = Command::new(d.join("a.out")).status().unwrap();
        assert!(st.success(), "{tag}: cross-compiler link+run failed: {st:?}");
        let _ = std::fs::remove_dir_all(&d);
    }
}

const ALIGNED_AGGREGATE_GCC_LINK: &str = r#"#include <cstddef>
#include <meta>

using namespace std::meta;
typedef int A8 __attribute__((aligned(16)));
extern A8 gx;

struct Injected;
consteval {
  define_aggregate(^^Injected, {
      data_member_spec(^^char, {.name = "c"}),
      data_member_spec(^^const A8, {.name = "a"}),
      data_member_spec(^^decltype(gx), {.name = "b"}),
      data_member_spec(remove_pointer(^^A8*), {.name = "d"}),
  });
}

struct Spliced {
  char c;
  typename [: ^^const A8 :] a;
  typename [: remove_pointer(^^A8*) :] d;
};

struct LayoutInfo {
  std::size_t sz_inj, al_inj, off_a, off_b, off_d;
  std::size_t sz_spl, al_spl, off_spl_a, off_spl_d;
};

LayoutInfo kiln_layout();
Injected kiln_make(char c, int a, int b, int d);
int kiln_read(const Injected& x, const Spliced& y);

#ifdef KILN_TU
LayoutInfo kiln_layout() {
  return {
      sizeof(Injected), alignof(Injected), offsetof(Injected, a), offsetof(Injected, b),
      offsetof(Injected, d),
      sizeof(Spliced), alignof(Spliced), offsetof(Spliced, a), offsetof(Spliced, d),
  };
}
Injected kiln_make(char c, int a, int b, int d) { return {c, a, b, d}; }
int kiln_read(const Injected& x, const Spliced& y) {
  return int(x.c) + x.a * 10 + x.b * 100 + x.d * 1000 + int(y.c) + y.a * 10000 + y.d * 100000;
}
#else
int main() {
  LayoutInfo k = kiln_layout();
  if (k.sz_inj != sizeof(Injected) || k.al_inj != alignof(Injected) ||
      k.off_a != offsetof(Injected, a) || k.off_b != offsetof(Injected, b) ||
      k.off_d != offsetof(Injected, d)) {
    return 1;
  }
  if (k.sz_spl != sizeof(Spliced) || k.al_spl != alignof(Spliced) ||
      k.off_spl_a != offsetof(Spliced, a) || k.off_spl_d != offsetof(Spliced, d)) {
    return 2;
  }
  Injected v = kiln_make(3, 4, 5, 6);
  if (v.c != 3 || v.a != 4 || v.b != 5 || v.d != 6) return 3;
  Spliced s{7, 8, 9};
  if (kiln_read(v, s) != 3 + 40 + 500 + 6000 + 7 + 80000 + 900000) return 4;
  return 0;
}
#endif
"#;

/// WP-4401 + WP-4402: a kiln TU defining layout-dependent functions over a
/// `define_aggregate` struct and a type-spliced struct containing GNU aligned
/// typedefs (including `remove_pointer(^^A8*)`) links cleanly against a g++-16
/// caller TU and agrees on size, alignment, field offsets, by-value return,
/// and by-reference field reads.
#[test]
fn gcc_define_aggregate_aligned_typedef_link() {
    let Some(gcc) = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty()) else {
        eprintln!("skipping: KILN_GCC is not set");
        return;
    };
    let Some(toolchain) = gcc_toolchain_of(Path::new(&gcc)) else {
        eprintln!("skipping: cannot derive --gcc-toolchain from KILN_GCC={gcc:?}");
        return;
    };
    let tc_arg = format!("--gcc-toolchain={}", toolchain.display());
    let d = scratch("aligned-agg-gcc");
    std::fs::write(d.join("t.cpp"), ALIGNED_AGGREGATE_GCC_LINK).unwrap();
    run(Command::new(kilnpp())
        .args(["-std=c++26", "-freflection", &tc_arg, "-DKILN_TU", "-c", "t.cpp", "-o", "k.o"])
        .current_dir(&d));
    let gcc_cmd = || {
        let mut c = Command::new(&gcc);
        c.args(["-std=c++26", "-freflection"]).current_dir(&d);
        c
    };
    run(gcc_cmd().args(["-c", "t.cpp", "-o", "main.o"]));
    run(gcc_cmd().args(["main.o", "k.o", "-o", "a.out"]));
    let st = Command::new(d.join("a.out")).status().unwrap();
    assert!(st.success(), "cross-compiler link+run failed: {st:?}");
    let _ = std::fs::remove_dir_all(&d);
}

const ALIGNED_DMS_MODULE_IFACE: &str = r#"
module;
#include <meta>
export module aligned_dms_mod;

typedef int A8 __attribute__((aligned(16)));
typedef A8* APtrA8 __attribute__((aligned(32)));

export constexpr std::meta::info d_a8 = std::meta::data_member_spec(^^A8, {.name = "a"});
export constexpr std::meta::info d_remptr =
    std::meta::data_member_spec(std::meta::remove_pointer(^^A8*), {.name = "b"});
export constexpr std::meta::info d_aptra8 = std::meta::data_member_spec(^^APtrA8, {.name = "p"});
"#;

const ALIGNED_DMS_MODULE_USE: &str = r#"
#include <cstddef>
#include <cstdio>
#include <meta>
import aligned_dms_mod;

struct Out;
consteval {
  std::meta::define_aggregate(^^Out, {
      std::meta::data_member_spec(^^char, {.name = "c"}),
      d_a8,
      d_remptr,
      d_aptra8,
  });
}

int main() {
  std::printf("%zu %zu %zu %zu %zu\n",
              sizeof(Out), alignof(Out),
              offsetof(Out, a), offsetof(Out, b), offsetof(Out, p));
  return 0;
}
"#;

const ALIGNED_DMS_GCC_REF: &str = r#"
#include <cstddef>
#include <cstdio>
#include <meta>

typedef int A8 __attribute__((aligned(16)));
typedef A8* APtrA8 __attribute__((aligned(32)));

constexpr std::meta::info d_a8 = std::meta::data_member_spec(^^A8, {.name = "a"});
constexpr std::meta::info d_remptr =
    std::meta::data_member_spec(std::meta::remove_pointer(^^A8*), {.name = "b"});
constexpr std::meta::info d_aptra8 = std::meta::data_member_spec(^^APtrA8, {.name = "p"});

struct Out;
consteval {
  std::meta::define_aggregate(^^Out, {
      std::meta::data_member_spec(^^char, {.name = "c"}),
      d_a8,
      d_remptr,
      d_aptra8,
  });
}

int main() {
  std::printf("%zu %zu %zu %zu %zu\n",
              sizeof(Out), alignof(Out),
              offsetof(Out, a), offsetof(Out, b), offsetof(Out, p));
  return 0;
}
"#;

/// WP-4401 + WP-4402: exporting `data_member_spec` of GNU aligned typedefs in
/// both `--bmi-kind 1` and `--bmi-kind 2` builds cleanly, compiles the `.pcm`
/// with `kiln -c m.pcm`, and produces the same `define_aggregate` layout
/// (`sizeof`, `alignof`, `offsetof`) as `g++-16`.
#[test]
fn gcc_module_carried_aligned_dms_kind1_and_kind2() {
    let Some(gcc) = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty()) else {
        eprintln!("skipping: KILN_GCC is not set");
        return;
    };
    let Some(toolchain) = gcc_toolchain_of(Path::new(&gcc)) else {
        eprintln!("skipping: cannot derive --gcc-toolchain from KILN_GCC={gcc:?}");
        return;
    };
    let tc_arg = format!("--gcc-toolchain={}", toolchain.display());
    let d = scratch("aligned-dms-mod");
    std::fs::write(d.join("m.cppm"), ALIGNED_DMS_MODULE_IFACE).unwrap();
    std::fs::write(d.join("use.cpp"), ALIGNED_DMS_MODULE_USE).unwrap();
    std::fs::write(d.join("ref.cpp"), ALIGNED_DMS_GCC_REF).unwrap();

    // GCC 16.1 reference output (single TU; GCC 16.1 does not serialize
    // data_member_spec across -fmodules CMIs).
    run(Command::new(&gcc)
        .args(["-std=c++26", "-freflection", "ref.cpp", "-o", "gcc_out"])
        .current_dir(&d));
    let gcc_out = Command::new(d.join("gcc_out")).output().unwrap();
    assert!(gcc_out.status.success());
    let expected = String::from_utf8(gcc_out.stdout).unwrap();
    assert_eq!(expected.trim(), "96 32 16 32 64");

    for kind in ["1", "2"] {
        let pcm = format!("m_k{kind}.pcm");
        let mo = format!("m_k{kind}.o");
        let uo = format!("use_k{kind}.o");
        let exe = format!("kiln_k{kind}");
        run(Command::new(kilnpp())
            .args([
                "-std=c++26",
                "-freflection",
                &tc_arg,
                &format!("-fkiln-bmi-kind={kind}"),
                "--precompile",
                "m.cppm",
                "-o",
                &pcm,
            ])
            .current_dir(&d));
        // Compiling the `.pcm` directly exercises carried-constant decoding on
        // the module file itself (`kiln -c m.pcm`).
        run(Command::new(kilnpp())
            .args(["-std=c++26", "-freflection", &tc_arg, "-c", &pcm, "-o", &mo])
            .current_dir(&d));
        run(Command::new(kilnpp())
            .args([
                "-std=c++26",
                "-freflection",
                &tc_arg,
                &format!("-fmodule-file=aligned_dms_mod={pcm}"),
                "-c",
                "use.cpp",
                "-o",
                &uo,
            ])
            .current_dir(&d));
        run(Command::new(&gcc).args([&uo, &mo, "-o", &exe]).current_dir(&d));
        let k_out = Command::new(d.join(&exe)).output().unwrap();
        assert!(k_out.status.success(), "kiln kind-{kind} binary failed");
        assert_eq!(
            String::from_utf8(k_out.stdout).unwrap(),
            expected,
            "kiln kind-{kind} layout diverged from g++-16"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

const POINTER_NTTP_DEFINE_STATIC_GCC_LINK: &str = r#"#include <array>
#include <meta>

struct Pair {
  int a;
  char b;
};

struct WrapPtr {
  const char* p;
};

constexpr std::array<int, 3> arr_i = {1, -2, 300};
constexpr std::array<Pair, 2> arr_p = {Pair{1, 'a'}, Pair{-5, 'z'}};
constexpr int a2d[2][2] = {{1, 2}, {3, 4}};
constexpr char str[] = "ab";
struct Base { int x; };
struct Derived : Base { int y; };
struct WithUnion { union { int u; long v; }; };
struct WithStruct { struct { int s1; int s2; }; };
constexpr Derived derived[] = {{1, 2}, {3, 4}};
constexpr WithUnion unions[] = {{.u = 5}, {.v = 6}};
constexpr WithStruct structs[] = {{7, 8}, {9, 10}};
struct L : Base {};
struct R : Base {};
struct Diamond : L, R {};
constexpr Diamond repeated[] = {{{{13}}, {{14}}}};
struct Other { int z; };
struct Both : Base, Other {};
constexpr Both twice[] = {{{1}, {2}}, {{3}, {4}}};

struct WholePointer { const int (*p)[3]; };
constexpr auto entire_int = &[:std::meta::reflect_constant_array(arr_i):];
constexpr auto entire_str = &[:std::meta::reflect_constant_array(str):];

template <const char* S>
struct XC {
  static int check();
};
template <const int* P>
struct XI {
  static int check();
};
template <const Pair* P>
struct XP {
  static int check();
};
template <const int (*P)[2]>
struct X2D {
  static int check();
};
template <WrapPtr W>
struct XW {
  static int check();
};
template <auto P>
struct XM {
  static int check();
};
template <const int (*P)[3]> struct XA { static int check(); };
template <const char (*P)[3]> struct XS { static int check(); };
template <WholePointer W> struct XAW { static int check(); };
template <auto P> struct XBase { static int check(); };

#ifdef DEF_TU
template <const char* S>
int XC<S>::check() {
  return S[0] == '\0' ? 0 : (unsigned char)S[0] + (unsigned char)S[1];
}
template <const int* P>
int XI<P>::check() {
  return P[0] + P[1] + P[2];
}
template <const Pair* P>
int XP<P>::check() {
  return P[0].a + P[0].b + P[1].a + P[1].b;
}
template <const int (*P)[2]>
int X2D<P>::check() {
  return P[0][0] + P[0][1] + P[1][0] + P[1][1];
}
template <WrapPtr W>
int XW<W>::check() {
  return (unsigned char)W.p[0] + (unsigned char)W.p[1];
}
template <auto P>
int XM<P>::check() {
  return *P;
}
template <const int (*P)[3]> int XA<P>::check() { return (*P)[2]; }
template <const char (*P)[3]> int XS<P>::check() { return (*P)[1]; }
template <WholePointer W> int XAW<W>::check() { return (*W.p)[0]; }
template <auto P> int XBase<P>::check() { return sizeof(*P); }

template struct XC<std::define_static_string("ab")>;
template struct XC<std::define_static_string("")>;
template struct XC<std::define_static_string("\xff\x80")>;
template struct XI<std::define_static_array(arr_i).data()>;
template struct XP<std::define_static_array(arr_p).data()>;
template struct X2D<std::define_static_array(a2d).data()>;
template struct XW<WrapPtr{std::define_static_string("ab")}>;
template struct XM<&std::define_static_array(derived)[1].x>;
template struct XM<&std::define_static_array(unions)[0].u>;
template struct XM<&std::define_static_array(unions)[1].v>;
template struct XM<&std::define_static_array(structs)[1].s2>;
template struct XM<&std::define_static_array(repeated)[0].L::x>;
template struct XM<&std::define_static_array(repeated)[0].R::x>;
template struct XA<entire_int>;
template struct XS<entire_str>;
template struct XAW<WholePointer{entire_int}>;
template struct XBase<static_cast<const Other*>(&std::define_static_array(twice)[1])>;
#else
extern template struct XC<std::define_static_string("ab")>;
extern template struct XC<std::define_static_string("")>;
extern template struct XC<std::define_static_string("\xff\x80")>;
extern template struct XI<std::define_static_array(arr_i).data()>;
extern template struct XP<std::define_static_array(arr_p).data()>;
extern template struct X2D<std::define_static_array(a2d).data()>;
extern template struct XW<WrapPtr{std::define_static_string("ab")}>;
extern template struct XM<&std::define_static_array(derived)[1].x>;
extern template struct XM<&std::define_static_array(unions)[0].u>;
extern template struct XM<&std::define_static_array(unions)[1].v>;
extern template struct XM<&std::define_static_array(structs)[1].s2>;
extern template struct XM<&std::define_static_array(repeated)[0].L::x>;
extern template struct XM<&std::define_static_array(repeated)[0].R::x>;
extern template struct XA<entire_int>;
extern template struct XS<entire_str>;
extern template struct XAW<WholePointer{entire_int}>;
extern template struct XBase<static_cast<const Other*>(&std::define_static_array(twice)[1])>;

int main() {
  if (XC<std::define_static_string("ab")>::check() != ('a' + 'b')) return 1;
  if (XC<std::define_static_string("")>::check() != 0) return 2;
  if (XC<std::define_static_string("\xff\x80")>::check() != (0xff + 0x80)) return 3;
  if (XI<std::define_static_array(arr_i).data()>::check() != (1 - 2 + 300)) return 4;
  if (XP<std::define_static_array(arr_p).data()>::check() != (1 + 'a' - 5 + 'z')) return 5;
  if (X2D<std::define_static_array(a2d).data()>::check() != 10) return 6;
  if (XW<WrapPtr{std::define_static_string("ab")}>::check() != ('a' + 'b')) return 7;
  if (XM<&std::define_static_array(derived)[1].x>::check() != 3) return 8;
  if (XM<&std::define_static_array(unions)[0].u>::check() != 5) return 9;
  if (XM<&std::define_static_array(unions)[1].v>::check() != 6) return 10;
  if (XM<&std::define_static_array(structs)[1].s2>::check() != 10) return 11;
  if (XM<&std::define_static_array(repeated)[0].L::x>::check() != 13) return 12;
  if (XM<&std::define_static_array(repeated)[0].R::x>::check() != 14) return 13;
  if (XA<entire_int>::check() != 300) return 14;
  if (XS<entire_str>::check() != 'b') return 15;
  if (XAW<WholePointer{entire_int}>::check() != 1) return 16;
  if (XBase<static_cast<const Other*>(&std::define_static_array(twice)[1])>::check() != sizeof(Other)) return 17;
  return 0;
}
#endif
"#;

/// WP-4418: pointer NTTPs to `define_static_string` and `define_static_array`
/// objects (char strings, int arrays, class arrays, 2D arrays, and pointers
/// wrapped in class NTTPs), including inherited and anonymous aggregate
/// members, match g++-16 symbol-for-symbol and cross-link+run
/// in both directions (`kiln` defines / `g++-16` calls, and `g++-16` defines /
/// `kiln` calls) under default, `-fsigned-char`, and `-funsigned-char`.
#[test]
fn gcc_pointer_nttp_define_static_link_both_directions() {
    let Some(gcc) = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty()) else {
        eprintln!("skipping: KILN_GCC is not set");
        return;
    };
    if !have("nm") {
        eprintln!("skipping: nm not found");
        return;
    }
    let Some(toolchain) = gcc_toolchain_of(Path::new(&gcc)) else {
        eprintln!("skipping: cannot derive --gcc-toolchain from KILN_GCC={gcc:?}");
        return;
    };
    let tc_arg = format!("--gcc-toolchain={}", toolchain.display());
    for (tag, extra) in [
        ("default", &[][..]),
        ("signed-char", &["-fsigned-char"][..]),
        ("unsigned-char", &["-funsigned-char"][..]),
    ] {
        let d = scratch(&format!("ptr-nttp-gcc-{tag}"));
        std::fs::write(d.join("t.cpp"), POINTER_NTTP_DEFINE_STATIC_GCC_LINK).unwrap();
        let kiln_cmd = || {
            let mut c = Command::new(kilnpp());
            c.args(["-std=c++26", "-freflection", &tc_arg]).args(extra).current_dir(&d);
            c
        };
        let gcc_cmd = || {
            let mut c = Command::new(&gcc);
            c.args(["-std=c++26", "-freflection"]).args(extra).current_dir(&d);
            c
        };

        run(kiln_cmd().args(["-DDEF_TU", "-c", "t.cpp", "-o", "k_def.o"]));
        run(gcc_cmd().args(["-DDEF_TU", "-c", "t.cpp", "-o", "g_def.o"]));
        run(kiln_cmd().args(["-c", "t.cpp", "-o", "k_call.o"]));
        run(gcc_cmd().args(["-c", "t.cpp", "-o", "g_call.o"]));

        // Exact symbol equality on every defined specialization.
        let defs = |obj| -> BTreeSet<String> {
            nm(&d, obj)
                .into_iter()
                .filter(|(n, kind)| kind == "W" && n.starts_with("_ZN") && n.ends_with("5checkEv"))
                .map(|(n, _)| n)
                .collect()
        };
        let (k, g) = (defs("k_def.o"), defs("g_def.o"));
        assert_eq!(k.len(), 17, "{tag}: expected 17 check() specializations: {k:?}");
        assert_eq!(k, g, "{tag}: WP-4418 pointer-NTTP symbol mismatch vs g++-16");

        // Direction 1: kiln defines, g++-16 calls.
        run(gcc_cmd().args(["g_call.o", "k_def.o", "-o", "dir1.out"]));
        let st1 = Command::new(d.join("dir1.out")).status().unwrap();
        assert!(st1.success(), "{tag}: dir1 (kiln def + gcc call) failed: {st1:?}");

        // Direction 2: g++-16 defines, kiln calls.
        run(gcc_cmd().args(["k_call.o", "g_def.o", "-o", "dir2.out"]));
        let st2 = Command::new(d.join("dir2.out")).status().unwrap();
        assert!(st2.success(), "{tag}: dir2 (gcc def + kiln call) failed: {st2:?}");

        let _ = std::fs::remove_dir_all(&d);
    }
}

/// The whole-array address and array decay share storage. Their pointer
/// types select different specializations, as do two inherited fields of
/// the same name in different base subobjects.
#[test]
fn frozen_pointer_nttps_keep_distinct_specializations() {
    let d = scratch("frozen-pointer-identity");
    std::fs::write(
        d.join("t.cpp"),
        r#"#include "kiln_meta.h"
constexpr int values[] = {7, 8};
constexpr auto element = std::define_static_array(values).data();
constexpr auto array = &[:std::meta::reflect_constant_array(values):];
constexpr auto object = std::define_static_object(values);
static_assert(array == object);
static_assert(static_cast<const void*>(element) == static_cast<const void*>(array));
template<auto P> int size() { return sizeof(*P); }

struct Left { int x; };
struct Right { int x; };
struct Both : Left, Right {};
constexpr Both members[] = {{{3}, {5}}};
constexpr auto frozen = std::define_static_array(members).data();
template<auto P> int read() { return *P; }
constexpr Both more_members[] = {{{3}, {5}}, {{7}, {9}}};
constexpr auto both = std::define_static_array(more_members).data();

template<std::meta::info R> int pointer_kind() {
  if constexpr (std::meta::type_of(R) == ^^const void*) return 2;
  else return 1;
}
template<auto P> bool both_pointer_kinds() {
  using std::meta::reflect_constant;
  return pointer_kind<reflect_constant(P)>() == 1
      && pointer_kind<reflect_constant(static_cast<const void*>(P))>() == 2;
}
template<class T> constexpr int cv_kind = 0;
template<class T> constexpr int cv_kind<const T*> = 1;
template<class T> constexpr int cv_kind<const volatile T*> = 3;
template<auto P> int deduced_cv_kind() { return cv_kind<decltype(P)>; }
template<std::meta::info R> int reflected_cv_kind() {
  return cv_kind<typename [:std::meta::type_of(R):]>;
}
template<auto P, class T> bool all_pointer_cv_kinds(const T*) {
  using std::meta::reflect_constant;
  constexpr auto volatile_p = static_cast<const volatile T*>(P);
  constexpr auto mutable_p = const_cast<T*>(P);
  return deduced_cv_kind<P>() == 1
      && deduced_cv_kind<volatile_p>() == 3
      && deduced_cv_kind<mutable_p>() == 0
      && reflected_cv_kind<reflect_constant(P)>() == 1
      && reflected_cv_kind<reflect_constant(volatile_p)>() == 3
      && reflected_cv_kind<reflect_constant(mutable_p)>() == 0;
}
constexpr char const* str = std::define_static_string("xy");

struct Pair { int x, y; };
constexpr Pair pairs[] = {{1, 2}, {3, 4}};
constexpr const Pair *pair = std::define_static_array(pairs).data();

int main() {
  if (size<element>() != sizeof(int)) return 1;
  if (size<array>() != sizeof(values) || size<object>() != sizeof(values)) return 2;
  if (read<&frozen->Left::x>() != 3) return 3;
  if (read<&frozen->Right::x>() != 5) return 4;
  if (size<&both[1]>() != sizeof(Both)) return 5;
  if (size<static_cast<const Right*>(&both[1])>() != sizeof(Right)) return 6;
  if (!both_pointer_kinds<element>() || !both_pointer_kinds<element + 1>()) return 7;
  if (!both_pointer_kinds<&pair->y>() || !both_pointer_kinds<&pair[1].x>()) return 8;
  if (!both_pointer_kinds<str>() || !both_pointer_kinds<str + 1>()) return 9;
  if (!both_pointer_kinds<array>()) return 10;
  if (!all_pointer_cv_kinds<element>(element)) return 11;
  if (!all_pointer_cv_kinds<element + 1>(element)) return 12;
  if (!all_pointer_cv_kinds<&pair->y>(&pair->y)) return 13;
  if (!all_pointer_cv_kinds<static_cast<const Right*>(&both[1])>(
          static_cast<const Right*>(&both[1]))) return 14;
  if (!all_pointer_cv_kinds<str>(str) || !all_pointer_cv_kinds<str + 1>(str)) return 15;
}
"#,
    )
    .unwrap();
    for mode in ["gcc", "kiln"] {
        let flag = format!("-fkiln-reflection-mangling={mode}");
        for char_mode in ["-fsigned-char", "-funsigned-char"] {
            kiln(&d, &[&flag, char_mode, "t.cpp", "-o", "t.out"]);
            run(&mut Command::new(d.join("t.out")));
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

const ZTA_UNION_BITFIELD_GCC_COMPAT: &str = r"#include <meta>

using MyChar = char;
typedef int MyInt;
enum E : int { EA = 1, EB = 2 };
enum class EC : unsigned short { X = 3 };

union U4 { char s[4]; int x; };
union U4_2 { int x; char s[4]; };
union USC { int x; signed char s[2]; };
union UUC { int x; unsigned char s[2]; };
union UC8 { int x; char8_t s[2]; };
union UTd { int x; MyChar s[2]; };
struct Inner { char s[4]; };
union UWrap { int x; Inner in; };
struct WrapU4 { U4 u; };

struct BF1 {
  int i1 : 1;
  int i3 : 3;
  int i8 : 8;
  int i9 : 9;
  int i16 : 16;
  int i17 : 17;
  int i32 : 32;
};
struct BF2 {
  unsigned u1 : 1;
  unsigned u5 : 5;
  unsigned u8 : 8;
  unsigned u9 : 9;
  unsigned u16 : 16;
  unsigned u17 : 17;
  unsigned u32 : 32;
};
struct BF3 {
  long l3 : 3;
  long l32 : 32;
  long l33 : 33;
  long l64 : 64;
  long long ll3 : 3;
  long long ll33 : 33;
  long long ll64 : 64;
  unsigned long long ull33 : 33;
  unsigned long long ull64 : 64;
};
struct BF4 {
  signed char sc3 : 3;
  unsigned char uc5 : 5;
  char c3 : 3;
  char c8 : 8;
  short s3 : 3;
  short s9 : 9;
  unsigned short us5 : 5;
  unsigned short us9 : 9;
  bool b1 : 1;
  bool b4 : 4;
  E e3 : 3;
  E e32 : 32;
  EC ec3 : 3;
  EC ec16 : 16;
  MyInt mi3 : 3;
  bool b9 : 9;
};

// Top-level non-NUL char arrays & typedef'd element types.
constexpr char top_nonul[2] = {'a', 'b'};
constexpr char top_mid_nul[3] = {'a', 0, 'b'};
constexpr char top_neg_nonul[2] = {(char)-1, (char)-2};
constexpr signed char top_sc_nonul[2] = {-1, -2};
constexpr unsigned char top_uc_nonul[2] = {200, 201};
constexpr char8_t top_c8_nonul[2] = {u8'a', u8'b'};
constexpr MyChar top_td_nul[3] = {'x', 'y', 0};
constexpr MyChar top_td_nonul[2] = {'a', 'b'};

// Union member char arrays (NUL-terminated, non-NUL, all-zero, wrapped).
constexpr U4 u4_brace_nul[1] = {{.s = {'a', 'b', 0, 0}}};
constexpr U4 u4_brace_nonul[1] = {{.s = {'a', 'b', 'c', 'd'}}};
constexpr U4_2 u4_2_zero[1] = {{.s = {}}};
constexpr USC usc_nul[1] = {{.s = {-1, 0}}};
constexpr USC usc_nonul[1] = {{.s = {-1, -2}}};
constexpr UUC uuc_nonul[1] = {{.s = {200, 201}}};
constexpr UC8 uc8_nonul[1] = {{.s = {u8'a', u8'b'}}};
constexpr UTd utd_nul[1] = {{.s = {'a', 0}}};
constexpr UTd utd_nonul[1] = {{.s = {'a', 'b'}}};
constexpr UWrap uwrap_brace[1] = {{.in = {{'a', 'b', 0, 0}}}};
constexpr WrapU4 wrap_u4_nul[1] = {{U4{.s = {'a', 'b', 0, 0}}}};

// Bit-field structs.
constexpr BF1 bf1_arr[1] = {{-1, -1, -2, -200, -300, -50000, -1}};
constexpr BF2 bf2_arr[1] = {{1, 31, 200, 300, 50000, 70000, 1}};
constexpr BF3 bf3_arr[1] = {{-1, -1, -1, -1, -1, -1, -1, 5000000000ULL, 1}};
constexpr BF4 bf4_arr[1] = {{-1, 31, 1, 1, -1, -200, 31, 300, true, true, EB, EB, EC::X, EC::X, -1, true}};

template <std::meta::info R>
int fi() {
  return 1;
}

template <const auto* P>
const void* fp() {
  return P;
}

int trigger_all() {
  int r = fi<std::meta::reflect_constant_array(top_nonul)>()
        + fi<std::meta::reflect_constant_array(top_mid_nul)>()
        + fi<std::meta::reflect_constant_array(top_neg_nonul)>()
        + fi<std::meta::reflect_constant_array(top_sc_nonul)>()
        + fi<std::meta::reflect_constant_array(top_uc_nonul)>()
        + fi<std::meta::reflect_constant_array(top_c8_nonul)>()
        + fi<std::meta::reflect_constant_array(top_td_nul)>()
        + fi<std::meta::reflect_constant_array(top_td_nonul)>()
        + fi<std::meta::reflect_constant_array(u4_brace_nul)>()
        + fi<std::meta::reflect_constant_array(u4_brace_nonul)>()
        + fi<std::meta::reflect_constant_array(u4_2_zero)>()
        + fi<std::meta::reflect_constant_array(usc_nul)>()
        + fi<std::meta::reflect_constant_array(usc_nonul)>()
        + fi<std::meta::reflect_constant_array(uuc_nonul)>()
        + fi<std::meta::reflect_constant_array(uc8_nonul)>()
        + fi<std::meta::reflect_constant_array(utd_nul)>()
        + fi<std::meta::reflect_constant_array(utd_nonul)>()
        + fi<std::meta::reflect_constant_array(uwrap_brace)>()
        + fi<std::meta::reflect_constant_array(wrap_u4_nul)>()
        + fi<std::meta::reflect_constant_array(bf1_arr)>()
        + fi<std::meta::reflect_constant_array(bf2_arr)>()
        + fi<std::meta::reflect_constant_array(bf3_arr)>()
        + fi<std::meta::reflect_constant_array(bf4_arr)>();
  const void* ps[] = {
      fp<std::define_static_array(top_nonul).data()>(),
      fp<std::define_static_array(top_td_nul).data()>(),
      fp<std::define_static_array(top_td_nonul).data()>(),
      fp<std::define_static_array(u4_brace_nul).data()>(),
      fp<std::define_static_array(bf1_arr).data()>(),
      fp<std::define_static_array(bf2_arr).data()>(),
  };
  return r + (ps[0] != nullptr);
}
";

/// WP-4417: symbol-exact checks against g++-16 for `_ZTA` frozen constant
/// objects covering (1) union member char arrays (NUL-terminated and non-NUL,
/// with GCC's inner `tl` wrapper), (2) narrowed bit-field literal types
/// (`int:3` -> `Lan1E`, `unsigned:5` -> `Lh31E`, etc.), (3) top-level char
/// arrays not ending in NUL, and (4) typedef'd element types, under default,
/// `-fsigned-char`, and `-funsigned-char`.
#[test]
fn gcc_zta_union_char_array_and_bitfield_symbols() {
    let Some(gcc) = std::env::var_os("KILN_GCC").filter(|g| !g.is_empty()) else {
        eprintln!("skipping: KILN_GCC is not set");
        return;
    };
    if !have("nm") {
        eprintln!("skipping: nm not found");
        return;
    }
    let Some(toolchain) = gcc_toolchain_of(Path::new(&gcc)) else {
        eprintln!("skipping: cannot derive --gcc-toolchain from KILN_GCC={gcc:?}");
        return;
    };
    let tc_arg = format!("--gcc-toolchain={}", toolchain.display());
    for (tag, extra) in [
        ("default", &[][..]),
        ("signed-char", &["-fsigned-char"][..]),
        ("unsigned-char", &["-funsigned-char"][..]),
    ] {
        let d = scratch(&format!("zta-4417-gcc-{tag}"));
        std::fs::write(d.join("t.cpp"), ZTA_UNION_BITFIELD_GCC_COMPAT).unwrap();
        run(Command::new(kilnpp())
            .args(["-std=c++26", "-freflection", &tc_arg])
            .args(extra)
            .args(["-c", "t.cpp", "-o", "k.o"])
            .current_dir(&d));
        run(Command::new(&gcc)
            .args(["-std=c++26", "-freflection"])
            .args(extra)
            .args(["-c", "t.cpp", "-o", "g.o"])
            .current_dir(&d));
        let syms = |obj| -> BTreeSet<String> {
            nm(&d, obj)
                .into_iter()
                .filter(|(n, kind)| {
                    (kind == "W" || kind == "V")
                        && (n.starts_with("_Z2fiILDm")
                            || n.starts_with("_Z2fpITnPKDaX")
                            || n.starts_with("_ZTA"))
                })
                .map(|(n, _)| n)
                .collect()
        };
        let (k, g) = (syms("k.o"), syms("g.o"));
        // 22 distinct fi<> + 5 distinct fp<> + 5 distinct _ZTA globals
        // (`top_nonul` and `top_td_nonul` share one symbol).
        assert_eq!(k.len(), 32, "{tag}: expected 22 fi<> + 5 fp<> + 5 _ZTA globals: {k:?}");
        assert_eq!(k, g, "{tag}: WP-4417 symbol mismatch vs g++-16");
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// Derives `--gcc-toolchain=` from `gcc -print-search-dirs` (matching
/// `xtask::oracle::gcc_toolchain_of`, handling wrapper scripts).
fn gcc_toolchain_of(gcc: &Path) -> Option<PathBuf> {
    let o = Command::new(gcc).arg("-print-search-dirs").output().ok()?;
    let out = String::from_utf8_lossy(&o.stdout);
    let inst = out.lines().find_map(|l| l.strip_prefix("install:"))?.trim();
    // `<prefix>/lib/gcc/<triple>/<version>/` -> `<prefix>`.
    let mut p = PathBuf::from(inst);
    for _ in 0..4 {
        p = p.parent()?.to_path_buf();
    }
    std::fs::canonicalize(p).ok().filter(|d| d.is_dir())
}
