//! The mangling of reflection template arguments and the emission of
//! `std::meta::info`-templated entities (spec/reflection.md §8.3,
//! WP-501). kiln only: clang 19/22 lack `^^`, so the IR is checked
//! against pinned strings rather than an oracle (the per-kind table and
//! the cross-TU and GCC link tests are `kiln_driver/tests/
//! reflection_mangling.rs`).
//!
//! The kiln form (`-fkiln-reflection-mangling=kiln`, which these tests
//! pin; the default is the gcc form, WP-909): `<expr-primary> ::= L
//! u6__info <kind> <entity> E`, with `u6__info` a substitution candidate
//! and `<kind> <entity>` GCC 16.1's reflection encoding, so the string is
//! a function of the reflectee alone and the specializations are
//! `linkonce_odr`.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::Arc;

use kiln_abi::mangle::{AnonIds, mangle_decl};
use kiln_abi::{Arch, ReflectionMangling, Target};
use kiln_ast::decl::DeclKind;
use kiln_codegen::{CodegenOptions, emit};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// Parses `src` with `-freflection` and lowers it; returns the IR text
/// and the symbols of the function template specializations named `name`
/// mangled twice over one fresh [`AnonIds`], with its literal count.
fn lower(src: &str, name: &str) -> (String, Vec<String>, Vec<String>, u64) {
    lower_as(src, name, ReflectionMangling::Kiln)
}

/// [`lower`] with reflection mangling form `mode`.
fn lower_as(
    src: &str,
    name: &str,
    mode: ReflectionMangling,
) -> (String, Vec<String>, Vec<String>, u64) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::AArch64);
    let mut tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        target.clone(),
        &ParseOptions { reflection: true, ..ParseOptions::default() },
        ConstexprLimits::default(),
    );
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "parse errors: {errors:?}");
    let opts = CodegenOptions {
        source_filename: "t.cpp".to_owned(),
        reflection_mangling: mode,
        ..CodegenOptions::default()
    };
    let m = emit(&mut tu.ast, &mut tu.oven, &target, &opts).expect("codegen");
    let ir = m.to_string();
    let ast = &tu.ast;
    let specs: Vec<_> = ast
        .decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::Function
                && ast.spec_info(d).is_some()
                && kiln_abi::mangle::decl_name(ast, d) == name
        })
        .collect();
    let mut anon = AnonIds::with_reflection_mangling(mode);
    let first: Vec<String> = specs.iter().map(|&d| mangle_decl(ast, &mut anon, d)).collect();
    let second: Vec<String> = specs.iter().map(|&d| mangle_decl(ast, &mut anon, d)).collect();
    (ir, first, second, anon.reflection_literals())
}

/// The `define`d or global symbols of `ir` starting with `prefix`, with
/// their linkage word.
fn symbols(ir: &str, prefix: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in ir.lines() {
        let (link, rest) = if let Some(r) = line.strip_prefix("define ") {
            let w = r.split_whitespace().next().unwrap_or("");
            (w.to_owned(), r)
        } else if let Some(r) = line.strip_prefix('@') {
            let w = r.split(" = ").nth(1).and_then(|s| s.split_whitespace().next()).unwrap_or("");
            (w.to_owned(), line)
        } else {
            continue;
        };
        if let Some(at) = rest.find(&format!("@{prefix}")) {
            let s: String = rest[at + 1..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
                .collect();
            out.push((s, link));
        }
    }
    out
}

const SHAPES: &str = r"
using info = decltype(^^int);
using I = int;
using J = int;
struct P { int x; double y; };
template <info R> int f() { static int n = 0; return ++n; }
template <info R> int v = 1;
template <info R> struct S {
  static int count;
  virtual int get() const { return 1; }
};
template <info R> int S<R>::count = 0;
template <info A, info B> int two() { return 2; }
template <class T> struct Box {};
template <info R, class T> int h(Box<T>, T) { return 3; }
int use() {
  S<^^int> s;
  S<^^I>::count++;
  S<^^int>::count++;
  return f<^^int>() + f<^^I>() + f<^^J>() + f<^^int>() + v<^^P::x> + v<^^P::y>
       + s.get() + two<^^I, ^^J>() + two<^^int, ^^int>() + h<^^P>(Box<P>{}, P{});
}
";

/// [temp.type]/2, [basic.link] P2996R13: `^^int`, `^^I` and `^^J` are
/// three specializations, each spelled by its reflectee alone and defined
/// `linkonce_odr` (one per program).
#[test]
fn distinct_reflections_distinct_linkonce_symbols() {
    let (ir, first, _, _) = lower(SHAPES, "f");
    let f = symbols(&ir, "_Z1fILu6__info");
    let defs: BTreeSet<_> =
        f.iter().filter(|(s, _)| s.ends_with("Eiv")).map(|(s, _)| s.as_str()).collect();
    let want: BTreeSet<_> =
        ["_Z1fILu6__infotyiEEiv", "_Z1fILu6__infota1I_iEEiv", "_Z1fILu6__infota1J_iEEiv"].into();
    assert_eq!(defs, want, "{f:?}");
    assert_eq!(first.len(), 3);
    assert!(f.iter().all(|(_, l)| l == "linkonce_odr"), "{f:?}");
    // The static of each specialization is its own object, shared across
    // TUs like the function.
    let statics: BTreeSet<_> = symbols(&ir, "_ZZ1fILu6__info").into_iter().collect();
    let want: BTreeSet<_> = [
        "_ZZ1fILu6__infotyiEEivE1n",
        "_ZZ1fILu6__infota1I_iEEivE1n",
        "_ZZ1fILu6__infota1J_iEEivE1n",
    ]
    .into_iter()
    .map(|s| (s.to_owned(), "linkonce_odr".to_owned()))
    .collect();
    assert_eq!(statics, want);
    // The variable template, the class template's static member, vtable
    // and member function.
    for want in [
        "_Z1vILu6__infodm1P1xEE",
        "_Z1vILu6__infodm1P1yEE",
        "_ZN1SILu6__infotyiEE5countE",
        "_ZN1SILu6__infota1I_iEE5countE",
        "_ZTV1SILu6__infotyiEE",
        "_ZNK1SILu6__infotyiEE3getEv",
    ] {
        let s = symbols(&ir, want);
        assert!(!s.is_empty() && s.iter().all(|(_, l)| l == "linkonce_odr"), "{want}: {s:?}");
    }
}

/// A second reflection literal in one symbol reuses the info type
/// through the substitution table (`S_` is the template name `two`, `S0_`
/// the info type); the reflectee's own components are candidates too.
#[test]
fn second_literal_uses_substitution() {
    let (ir, ..) = lower(SHAPES, "two");
    let two: BTreeSet<_> = symbols(&ir, "_Z3twoILu6__info").into_iter().map(|(s, _)| s).collect();
    let want: BTreeSet<_> =
        ["_Z3twoILu6__infotyiELS0_tyiEEiv", "_Z3twoILu6__infota1I_iELS0_ta1J_iEEiv"]
            .into_iter()
            .map(str::to_owned)
            .collect();
    assert_eq!(two, want);
    // In `h<^^P>(Box<P>, P)`: S_ = h, S0_ = u6__info, S1_ = P (inside the
    // literal), so T0_ = S1_; S2_ = Box, S3_ = T0_, S4_ = Box<T0_>; the
    // second parameter is S3_.
    let h: Vec<_> = symbols(&ir, "_Z1hILu6__info").into_iter().map(|(s, _)| s).collect();
    assert!(
        !h.is_empty() && h.iter().all(|s| s == "_Z1hILu6__infoty1PES1_Ei3BoxIT0_ES3_"),
        "{h:?}"
    );
}

/// `-fkiln-reflection-mangling=gcc` spells the info type `Dm` (a builtin,
/// not a substitution candidate) and the literal `L Dm <kind> <entity>
/// E`; `kiln-hashed` writes the kiln form's body as a 128-bit FNV-1a
/// hash (`h <32 hex>`).
#[test]
fn gcc_and_hashed_forms() {
    let (ir, ..) = lower_as(SHAPES, "two", ReflectionMangling::Gcc);
    let two: BTreeSet<_> = symbols(&ir, "_Z3twoILDm").into_iter().map(|(s, _)| s).collect();
    let want: BTreeSet<_> = ["_Z3twoILDmtyiELDmtyiEEiv", "_Z3twoILDmta1I_iELDmta1J_iEEiv"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(two, want);
    assert!(symbols(&ir, "_Z1hILDmty1PES0_Ei3BoxIT0_ES2_").len() == 1, "{ir}");
    let (ir, first, second, _) = lower_as(SHAPES, "f", ReflectionMangling::KilnHashed);
    assert_eq!(first, second);
    let f: BTreeSet<_> = symbols(&ir, "_Z1fILu6__infoh").into_iter().map(|(s, _)| s).collect();
    assert_eq!(f.len(), 3, "{f:?}");
    for s in &f {
        let hex = s.strip_prefix("_Z1fILu6__infoh").and_then(|t| t.strip_suffix("EEiv"));
        assert!(
            hex.is_some_and(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit())),
            "{s}"
        );
    }
}

/// Mangling is a function of the TU: emitting it twice gives the same IR.
#[test]
fn deterministic() {
    let (a, ..) = lower(SHAPES, "f");
    let (b, ..) = lower(SHAPES, "f");
    assert_eq!(a, b);
}

/// 2,000 specializations differing only in the reflection: 2,000 distinct
/// `linkonce_odr` symbols, equal on a second mangling, and the mangler's
/// literal counter (`AnonIds::reflection_literals`) counts one literal
/// per symbol.
#[test]
fn two_thousand_specializations() {
    const N: usize = 2000;
    let mut src =
        String::from("using info = decltype(^^int);\ntemplate <info R> int spec() { return 1; }\n");
    for i in 0..N {
        let _ = writeln!(src, "struct C{i} {{}};");
    }
    src.push_str("int (*table[])() = {\n");
    for i in 0..N {
        let _ = writeln!(src, "  &spec<^^C{i}>,");
    }
    src.push_str("};\n");
    let (ir, first, second, literals) = lower(&src, "spec");
    assert_eq!(first.len(), N);
    assert_eq!(first, second, "a second mangling is identical");
    let distinct: BTreeSet<_> = first.iter().collect();
    assert_eq!(distinct.len(), N);
    assert_eq!(literals, 2 * N as u64);
    let defs = symbols(&ir, "_Z4specILu6__info");
    assert_eq!(defs.iter().filter(|(_, l)| l == "linkonce_odr").count(), N);
    assert!(first.iter().all(|s| s.starts_with("_Z4specILu6__infoty")), "{:?}", &first[..2]);
}

/// [expr.typeid]/1 (WP-879): the C++ runtime defines no `type_info` for
/// `std::meta::info`, so `typeid(info)` defines it where used, a weak
/// `linkonce_odr` `__fundamental_type_info` in a comdat, as g++-16 does
/// for `_ZTIDm`. In the kiln form it is `_ZTIu6__info`; nothing
/// else in the module names the info type.
#[test]
fn info_type_info_is_a_local_weak_definition() {
    let src = r"namespace std { class type_info { public: const char* name() const; }; }
using info = decltype(^^int);
const std::type_info& ti() { return typeid(info); }
";
    for (mode, m) in [(ReflectionMangling::Kiln, "u6__info"), (ReflectionMangling::Gcc, "Dm")] {
        let (ir, ..) = lower_as(src, "ti", mode);
        let lines: Vec<&str> = ir.lines().filter(|l| l.contains(m)).collect();
        let n = m.len() + 1;
        let want = [
            format!("$_ZTI{m} = comdat any"),
            format!("$_ZTS{m} = comdat any"),
            format!(
                "@_ZTI{m} = linkonce_odr dso_local constant {{ ptr, ptr }} {{ ptr getelementptr \
                 inbounds (ptr, ptr @_ZTVN10__cxxabiv123__fundamental_type_infoE, i64 2), ptr \
                 @_ZTS{m} }}, comdat, align 8"
            ),
            format!(
                "@_ZTS{m} = linkonce_odr dso_local constant [{n} x i8] c\"{m}\\00\", comdat, align 1"
            ),
            format!("  ret ptr @_ZTI{m}"),
        ];
        assert_eq!(lines, want.iter().map(String::as_str).collect::<Vec<_>>(), "{mode:?}: {ir}");
    }
}

/// [basic.link]/16.3.2 (WP-3899): a reflected direct base-class relationship
/// `(D, B)` is TU-local (emitted `internal`) if EITHER `D` OR `B` is TU-local,
/// and `linkonce_odr` only when both `D` and `B` are externally visible.
#[test]
fn base_spec_tu_local_linkage() {
    let src = r"
namespace std {
  using __kiln_size_t = decltype(sizeof 0);
  template <class T> struct allocator {
    using value_type = T;
    constexpr allocator() noexcept = default;
    constexpr T* allocate(__kiln_size_t n) { return static_cast<T*>(::operator new(n * sizeof(T))); }
    constexpr void deallocate(T* p, __kiln_size_t) noexcept { ::operator delete(p); }
  };
  template <class T, class A = allocator<T>> class vector {
    T* __begin_ = nullptr;
    T* __end_ = nullptr;
    T* __cap_ = nullptr;
   public:
    using value_type = T;
    using size_type = __kiln_size_t;
    constexpr vector() noexcept = default;
    constexpr ~vector() { if (__begin_) A().deallocate(__begin_, __kiln_size_t(__cap_ - __begin_)); }
    constexpr const T& operator[](size_type i) const noexcept { return __begin_[i]; }
  };
  namespace meta {
    using info = decltype(^^int);
    class access_context {
      consteval access_context(info s, info d) noexcept : __scope_(s), __designating_(d) {}
     public:
      static consteval access_context unchecked() noexcept { return {info(), info()}; }
     private:
      info __scope_;
      info __designating_;
    };
    consteval std::vector<info> bases_of(info r, access_context ctx);
  }
}
struct ExtBase {};
namespace {
  struct AB {};
  struct AD : ExtBase {};
}
struct D : AB {};
struct ED : ExtBase {};
template <std::meta::info R> int rb() { return 1; }
int use_rb() {
  constexpr auto b_d_ab = std::meta::bases_of(^^D, std::meta::access_context::unchecked())[0];
  constexpr auto b_ad_ext = std::meta::bases_of(^^AD, std::meta::access_context::unchecked())[0];
  constexpr auto b_ed_ext = std::meta::bases_of(^^ED, std::meta::access_context::unchecked())[0];
  return rb<b_d_ab>() + rb<b_ad_ext>() + rb<b_ed_ext>();
}
";
    let (ir, syms, _, _) = lower_as(src, "rb", ReflectionMangling::Gcc);
    assert_eq!(syms.len(), 3);
    let defs = symbols(&ir, "_Z2rbI");
    assert_eq!(defs.len(), 3, "expected 3 rb specializations in IR:\n{ir}");
    let find_link = |sym: &str| defs.iter().find(|(s, _)| s == sym).map_or("", |(_, l)| l.as_str());
    assert_eq!(find_link(&syms[0]), "internal", "rb<base(D, AB)> must be internal: {defs:?}");
    assert_eq!(find_link(&syms[1]), "internal", "rb<base(AD, ExtBase)> must be internal: {defs:?}");
    assert_eq!(
        find_link(&syms[2]),
        "linkonce_odr",
        "rb<base(ED, ExtBase)> must be linkonce_odr: {defs:?}"
    );
}

const CONST_OBJ_SRC: &str = r#"
namespace std::meta {
  using info = decltype(^^int);
  template <class T> consteval T extract(info r);
  template <class R> consteval info __kiln_reflect_constant_string(R&& r);
  template <class R> consteval info __kiln_reflect_constant_array(R&& r);
}
struct S { int x; int y; };
struct Wrap { const int* p; };
namespace { struct Local { int v; }; }
static int internal_var = 99;

template <const int* P> int f_int() { return *P; }
template <const int* P> int f_end() { return P[-1]; }
template <const char* P> int f_str() { return *P; }
template <const signed char* P> int f_schar() { return *P; }
template <const unsigned char* P> int f_uchar() { return *P; }
template <const int (*P)[2]> int f_arr_ptr() { return (*P)[0]; }
template <const int (&R)[2]> int f_arr_ref() { return R[0]; }
template <const int* const* P> int f_nested() { return **P; }
template <Wrap W> int f_wrap() { return *W.p; }
template <const Local* P> int f_local() { return P->v; }
template <const int* const* P> int f_internal_elem() { return **P; }
template <std::meta::info R> int f_info() { return 1; }

constexpr int a1[] = {10, 20};
constexpr int a2[] = {10, 21};
constexpr int a3[] = {10, 20};
constexpr S s1[] = {{1, 2}, {3, 4}};
constexpr signed char sc_nul[] = {97, 0};
constexpr signed char sc_neg[] = {-1, 0};
constexpr unsigned char uc_hi[] = {200, 0};
constexpr Local loc[] = {{77}};
constexpr const int* int_ptrs[] = {&internal_var};

constexpr auto r_a1 = std::meta::__kiln_reflect_constant_array(a1);
constexpr auto r_a2 = std::meta::__kiln_reflect_constant_array(a2);
constexpr auto r_a3 = std::meta::__kiln_reflect_constant_array(a3);
constexpr auto r_s1 = std::meta::__kiln_reflect_constant_string("alpha");
constexpr auto r_s2 = std::meta::__kiln_reflect_constant_string("beta");
constexpr auto r_empty = std::meta::__kiln_reflect_constant_string("");
constexpr auto r_sa1 = std::meta::__kiln_reflect_constant_array(s1);
constexpr auto r_sc1 = std::meta::__kiln_reflect_constant_array(sc_nul);
constexpr auto r_sc2 = std::meta::__kiln_reflect_constant_array(sc_neg);
constexpr auto r_uc = std::meta::__kiln_reflect_constant_array(uc_hi);
constexpr auto r_loc = std::meta::__kiln_reflect_constant_array(loc);
constexpr auto r_int = std::meta::__kiln_reflect_constant_array(int_ptrs);

constexpr const int* p1 = std::meta::extract<const int*>(r_a1);
constexpr const int* p2 = std::meta::extract<const int*>(r_a2);
constexpr const int* p3 = std::meta::extract<const int*>(r_a3);
constexpr const char* st1 = std::meta::extract<const char*>(r_s1);
constexpr const char* st2 = std::meta::extract<const char*>(r_s2);
constexpr const char* st0 = std::meta::extract<const char*>(r_empty);
constexpr const S* sp_s1 = std::meta::extract<const S*>(r_sa1);
constexpr const signed char* psc1 = std::meta::extract<const signed char*>(r_sc1);
constexpr const signed char* psc2 = std::meta::extract<const signed char*>(r_sc2);
constexpr const unsigned char* puc = std::meta::extract<const unsigned char*>(r_uc);
constexpr const int* dag1_src[] = {p1, p1};
constexpr const int* dag2_src[] = {p1, p2};
constexpr const int* const* dag1 = std::meta::extract<const int* const*>(
    std::meta::__kiln_reflect_constant_array(dag1_src));
constexpr const int* const* dag2 = std::meta::extract<const int* const*>(
    std::meta::__kiln_reflect_constant_array(dag2_src));
constexpr const Local* ploc = std::meta::extract<const Local*>(r_loc);
constexpr const int* const* pint = std::meta::extract<const int* const*>(r_int);

int use() {
  return f_int<p1>() + f_int<p2>() + f_int<p3>()
       + f_int<p1 + 1>() + f_end<p1 + 2>()
       + f_int<&sp_s1[1].y>()
       + f_str<st1>() + f_str<st2>() + f_str<st0>()
       + f_schar<psc1>() + f_schar<psc2>() + f_uchar<puc>()
       + f_arr_ptr<&std::meta::extract<const int (&)[2]>(r_a1)>()
       + f_arr_ref<std::meta::extract<const int (&)[2]>(r_a1)>()
       + f_nested<dag1>() + f_nested<dag2>()
       + f_wrap<Wrap{p1}>() + f_wrap<Wrap{p2}>()
       + f_local<ploc>() + f_internal_elem<pint>()
       + f_info<r_a1>() + f_info<r_a2>() + f_info<r_s1>();
}
"#;

/// [meta.define.static] (P3491R3), [temp.arg.nontype], [basic.link]/15
/// (WP-4293, WP-4418): constant-object pointers (`PtrBase::Const`, from
/// `reflect_constant_array` / `reflect_constant_string`) mangle in GCC 16.1's
/// length-prefixed source-name form (`L_Z<len>_ZTA...E`, built in a fresh
/// substitution table with GCC char-array rules; array-to-pointer decay at
/// offset 0 omits `so`, whole-array addresses keep it, and named member/index
/// subobjects use `dt`/`ix`) and never collide on `XLi0EE`; equal-content
/// arrays and strings emit one
/// `linkonce_odr` COMDAT `@_ZTA...` global (no `unnamed_addr`) and share one
/// `linkonce_odr` specialization unless the object's type or an embedded value
/// is TU-local (`internal`); reflection literals in `Gcc` mode match g++ 16.1's
/// `LDmvr<len>_ZTA...E`; and every symbol demangles cleanly with
/// `llvm-cxxfilt`.
const EXPECTED_CONST_OBJ_FNS: &[(&str, &str)] = &[
    ("_Z5f_intIXadL_Z24_ZTAXtlA2_KiLi10ELi20EEEEEEiv", "linkonce_odr"),
    ("_Z5f_intIXadL_Z24_ZTAXtlA2_KiLi10ELi21EEEEEEiv", "linkonce_odr"),
    ("_Z5f_intIXadixL_Z24_ZTAXtlA2_KiLi10ELi20EEEELl1EEEiv", "linkonce_odr"),
    ("_Z5f_endIXadsoKiL_Z24_ZTAXtlA2_KiLi10ELi20EEEE8pEEEiv", "linkonce_odr"),
    ("_Z5f_intIXaddtixL_Z41_ZTAXtlA2_K1StlS_Li1ELi2EEtlS_Li3ELi4EEEEELl1E1yEEiv", "linkonce_odr"),
    ("_Z5f_strIXadL_Z47_ZTAXtlA6_KcLS_97ELS_108ELS_112ELS_104ELS_97EEEEEEiv", "linkonce_odr"),
    ("_Z5f_strIXadL_Z40_ZTAXtlA5_KcLS_98ELS_101ELS_116ELS_97EEEEEEiv", "linkonce_odr"),
    ("_Z5f_strIXadL_Z14_ZTAXtlA1_KcEEEEEiv", "linkonce_odr"),
    ("_Z7f_scharIXadL_Z20_ZTAXtlA2_KaLS_97EEEEEEiv", "linkonce_odr"),
    ("_Z7f_scharIXadL_Z21_ZTAXtlA2_KaLS_255EEEEEEiv", "linkonce_odr"),
    ("_Z7f_ucharIXadL_Z21_ZTAXtlA2_KhLS_200EEEEEEiv", "linkonce_odr"),
    ("_Z9f_arr_ptrIXadsoA2_KiL_Z24_ZTAXtlA2_KiLi10ELi20EEEEEEEiv", "linkonce_odr"),
    ("_Z9f_arr_refIL_Z24_ZTAXtlA2_KiLi10ELi20EEEEEiv", "linkonce_odr"),
    (
        "_Z8f_nestedIXadL_Z80_ZTAXtlA2_KPKiadL_Z24_ZTAXtlA2_KiLi10ELi20EEEEadL_Z24_ZTAXtlA2_KiLi10ELi20EEEEEEEEEiv",
        "linkonce_odr",
    ),
    (
        "_Z8f_nestedIXadL_Z80_ZTAXtlA2_KPKiadL_Z24_ZTAXtlA2_KiLi10ELi20EEEEadL_Z24_ZTAXtlA2_KiLi10ELi21EEEEEEEEEiv",
        "linkonce_odr",
    ),
    ("_Z6f_wrapIXtl4WrapadL_Z24_ZTAXtlA2_KiLi10ELi20EEEEEEEiv", "linkonce_odr"),
    ("_Z6f_wrapIXtl4WrapadL_Z24_ZTAXtlA2_KiLi10ELi21EEEEEEEiv", "linkonce_odr"),
    ("_Z7f_localIXadL_Z46_ZTAXtlA1_KN12_GLOBAL__N_15LocalEtlS0_Li77EEEEEEEiv", "internal"),
    ("_Z15f_internal_elemIXadL_Z37_ZTAXtlA1_KPKiadL_ZL12internal_varEEEEEEiv", "internal"),
    ("_Z6f_infoILDmvr24_ZTAXtlA2_KiLi10ELi20EEEEEiv", "linkonce_odr"),
    ("_Z6f_infoILDmvr24_ZTAXtlA2_KiLi10ELi21EEEEEiv", "linkonce_odr"),
    ("_Z6f_infoILDmvr47_ZTAXtlA6_KcLS_97ELS_108ELS_112ELS_104ELS_97EEEEEiv", "linkonce_odr"),
];

const EXPECTED_CONST_OBJ_GLOBALS: &[(&str, &str, bool)] = &[
    ("_ZTAXtlA2_KiLi10ELi20EEE", "linkonce_odr", true),
    ("_ZTAXtlA2_KiLi10ELi21EEE", "linkonce_odr", true),
    ("_ZTAXtlA2_K1StlS_Li1ELi2EEtlS_Li3ELi4EEEE", "linkonce_odr", true),
    ("_ZTAXtlA6_KcLS_97ELS_108ELS_112ELS_104ELS_97EEE", "linkonce_odr", true),
    ("_ZTAXtlA5_KcLS_98ELS_101ELS_116ELS_97EEE", "linkonce_odr", true),
    ("_ZTAXtlA1_KcEE", "linkonce_odr", true),
    ("_ZTAXtlA2_KaLS_97EEE", "linkonce_odr", true),
    ("_ZTAXtlA2_KaLS_255EEE", "linkonce_odr", true),
    ("_ZTAXtlA2_KhLS_200EEE", "linkonce_odr", true),
    (
        "_ZTAXtlA2_KPKiadL_Z24_ZTAXtlA2_KiLi10ELi20EEEEadL_Z24_ZTAXtlA2_KiLi10ELi20EEEEEE",
        "linkonce_odr",
        true,
    ),
    (
        "_ZTAXtlA2_KPKiadL_Z24_ZTAXtlA2_KiLi10ELi20EEEEadL_Z24_ZTAXtlA2_KiLi10ELi21EEEEEE",
        "linkonce_odr",
        true,
    ),
    ("_ZTAXtlA1_KPKiadL_ZL12internal_varEEE", "internal", false),
];

#[test]
fn constant_object_pointer_nttp_mangling() {
    let (ir, f_int_syms, f_int_second, _) =
        lower_as(CONST_OBJ_SRC, "f_int", ReflectionMangling::Gcc);
    assert_eq!(f_int_syms, f_int_second);
    // p1 and p3 have identical content so there are 4 distinct f_int specs:
    // p1/p3, p2, p1+1, and &sp_s1[1].y.
    assert_eq!(f_int_syms.len(), 4, "expected 4 distinct f_int specs: {f_int_syms:?}");
    assert!(!ir.contains("XLi0EE"), "fallback XLi0EE must not appear in IR:\n{ir}");

    for &(sym, want_link) in EXPECTED_CONST_OBJ_FNS {
        let found = symbols(&ir, sym);
        assert!(
            found.iter().any(|(s, l)| s == sym && l == want_link),
            "expected {sym} with linkage {want_link}; got {found:?}\nIR:\n{ir}"
        );
    }

    // Emitted _ZTA constant objects: COMDAT linkonce_odr (or internal when
    // TU-local), never unnamed_addr, so pointer identity is preserved across TUs.
    for &(sym, want_link, want_comdat) in EXPECTED_CONST_OBJ_GLOBALS {
        let line = ir
            .lines()
            .find(|l| l.starts_with(&format!("@{sym} = ")))
            .unwrap_or_else(|| panic!("expected global @{sym} in IR:\n{ir}"));
        assert!(
            line.contains(&format!("= {want_link} ")),
            "expected {want_link} on @{sym}; got: {line}"
        );
        assert!(
            !line.contains("unnamed_addr"),
            "template parameter object @{sym} must not be unnamed_addr: {line}"
        );
        if want_comdat {
            assert!(
                line.contains(", comdat"),
                "externally visible @{sym} must be in a comdat: {line}"
            );
            assert!(
                ir.lines().any(|l| l == format!("${sym} = comdat any")),
                "missing comdat definition for ${sym}"
            );
        }
    }

    // Demangle every _ZTA / pointer NTTP symbol (excluding C++26 `LDm`
    // reflection literals, which llvm-cxxfilt-22 does not decode yet) and
    // verify the outer symbol demangles cleanly (GCC's length-prefixed
    // `L_Z<len>_ZTA...E` source-name spelling intentionally prints the
    // embedded `_ZTA...` identifier verbatim inside `llvm-cxxfilt`).
    let to_demangle: Vec<&str> = EXPECTED_CONST_OBJ_FNS
        .iter()
        .map(|(s, _)| *s)
        .filter(|s| !s.contains("LDm"))
        .chain(EXPECTED_CONST_OBJ_GLOBALS.iter().map(|(s, _, _)| *s))
        .collect();
    if let Some((tool, demangled)) = demangle_symbols(&to_demangle) {
        assert_eq!(demangled.len(), to_demangle.len(), "{tool} output length mismatch");
        for (raw, out) in to_demangle.iter().zip(&demangled) {
            assert_ne!(out, raw, "{tool} failed to demangle {raw}");
            if !raw.contains("L_Z") {
                assert!(
                    !out.contains("_ZTA") && !out.contains("_Z"),
                    "{tool} left raw mangled fragment in {raw} -> {out}"
                );
            }
        }
    }
}

/// Runs the first available Itanium demangler over `names`, returning
/// `(tool_name, demangled_lines)`.
fn demangle_symbols(names: &[&str]) -> Option<(&'static str, Vec<String>)> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    for tool in ["llvm-cxxfilt-22", "llvm-cxxfilt-19", "llvm-cxxfilt", "c++filt"] {
        let Ok(mut child) = Command::new(tool)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        let mut input = String::new();
        for n in names {
            input.push_str(n);
            input.push('\n');
        }
        if child.stdin.take().is_none_or(|mut s| s.write_all(input.as_bytes()).is_err()) {
            continue;
        }
        if let Ok(out) = child.wait_with_output()
            && out.status.success()
        {
            let lines = String::from_utf8_lossy(&out.stdout).lines().map(str::to_owned).collect();
            return Some((tool, lines));
        }
    }
    None
}
