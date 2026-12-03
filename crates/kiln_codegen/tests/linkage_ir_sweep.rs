//! Sweep comparing `Ast::linkage` against `kiln_abi::mangle::is_internal_symbol`
//! and the emitted LLVM IR linkage for every symbol (WP-3899).
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Arc;

use kiln_abi::mangle::{AnonIds, is_internal_symbol, mangle_decl};
use kiln_abi::{Arch, Target};
use kiln_ast::decl::DeclKind;
use kiln_ast::linkage::Linkage;
use kiln_codegen::{CodegenOptions, emit};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// Parses `src`, emits LLVM IR, and returns `(ir_symbols, mismatches)` where
/// `ir_symbols` maps symbol name -> `ir_is_internal` (`define internal` or
/// `@sym = internal ...`).
fn check_ir_agreement(src: &str, reflection: bool) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("sweep.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { std: Std::Cxx26, reflection, ..ParseOptions::default() };
    let mut tu =
        parse_tu(&sm, &interner, file, &engine, target.clone(), &opts, ConstexprLimits::default());
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "parse errors: {errors:?}");
    let cg_opts =
        CodegenOptions { source_filename: "sweep.cpp".to_owned(), ..CodegenOptions::default() };
    let m = emit(&mut tu.ast, &mut tu.oven, &target, &cg_opts).expect("codegen");
    let ir = m.to_string();

    // Parse every defined function and global variable from LLVM IR.
    let ir_syms = parse_ir_linkage(&ir);

    let ast = &tu.ast;
    let mut anon = AnonIds::new();
    let mut checked = 0usize;
    let mut mismatches = Vec::new();
    for d in ast.decls.ids() {
        if ast.first(d) != d {
            continue;
        }
        let k = ast.decls.get(d).kind();
        let is_sym_decl = matches!(
            k,
            DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
                | DeclKind::Var
                | DeclKind::VarTemplateSpecialization
                | DeclKind::TemplateParamObject
        );
        if !is_sym_decl {
            continue;
        }
        if matches!(k, DeclKind::CXXConstructor | DeclKind::CXXDestructor) {
            continue;
        }
        let sym = mangle_decl(ast, &mut anon, d);
        let Some(&ir_internal) = ir_syms.get(&sym) else {
            continue;
        };
        let ast_link = ast.linkage(d);
        let mangle_internal = is_internal_symbol(ast, d);
        if ast_link == Linkage::None {
            // Only local entities (static locals, closure call ops, local class
            // methods, members of unnamed classes without typedef names) may
            // have `Linkage::None`; namespace-scope/specialization symbols must
            // never collapse to `Linkage::None`.
            let allowed_none = is_local_or_anon_scoped(ast, d);
            if !allowed_none {
                mismatches.push(format!(
                    "{sym} ({k:?}): unexpected Linkage::None (ir_internal={ir_internal})"
                ));
            } else if mangle_internal != ir_internal {
                mismatches.push(format!(
                    "{sym} ({k:?}): Linkage::None, is_internal_symbol={mangle_internal}, ir_internal={ir_internal}"
                ));
            }
            checked += 1;
            continue;
        }
        let ast_internal = ast_link == Linkage::Internal;
        if ast_internal != ir_internal || ast_internal != mangle_internal {
            mismatches.push(format!(
                "{sym} ({k:?}): Ast::linkage={ast_link:?}, is_internal_symbol={mangle_internal}, ir_internal={ir_internal}"
            ));
        }
        checked += 1;
    }
    assert!(checked > 0, "expected at least one checked symbol");
    assert!(
        mismatches.is_empty(),
        "linkage/IR mismatches ({checked} checked):\n{}",
        mismatches.join("\n")
    );
}

fn is_local_or_anon_scoped(ast: &kiln_ast::Ast, d: kiln_ast::DeclId) -> bool {
    let mut cur = ast.semantic_parent(d);
    while let Some(p) = cur {
        let n = ast.decls.get(p);
        let pk = n.kind();
        if pk.is_function() || ast.closure_lambda(p).is_some() {
            return true;
        }
        if matches!(
            pk,
            DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization
        ) && n.name().is_empty()
            && ast.decls.typedef_for_anon(p).is_none()
        {
            return true;
        }
        cur = ast.semantic_parent(p);
    }
    false
}

fn parse_ir_linkage(ir: &str) -> BTreeMap<String, bool> {
    let mut ir_syms: BTreeMap<String, bool> = BTreeMap::new();
    for line in ir.lines() {
        if let Some(rest) = line.strip_prefix("define ") {
            let is_internal = rest.starts_with("internal ") || rest.starts_with("private ");
            if let Some(at) = rest.find('@') {
                let sym = extract_sym(&rest[at + 1..]);
                ir_syms.insert(sym, is_internal);
            }
        } else if let Some(rest) = line.strip_prefix('@')
            && let Some((lhs, rhs)) = rest.split_once(" = ")
        {
            if rhs.starts_with("external ") || rhs.starts_with("declare ") {
                continue;
            }
            let sym = extract_sym(lhs);
            let is_internal = rhs.starts_with("internal ") || rhs.starts_with("private ");
            ir_syms.insert(sym, is_internal);
        }
    }
    ir_syms
}

/// Compares kiln's emitted IR symbol linkages against `clang++-N` (controlled
/// by `KILN_ORACLE`, defaulting to `22`) on a non-reflection C++23 source.
fn check_ir_vs_clang(src: &str) {
    let oracle = std::env::var("KILN_ORACLE").unwrap_or_else(|_| "22".to_owned());
    let clang = format!("clang++-{oracle}");
    let Ok(mut child) = Command::new(&clang)
        .args(["-x", "c++", "-std=c++23", "-S", "-emit-llvm", "-O0", "-o", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return;
    };
    child.stdin.take().expect("stdin").write_all(src.as_bytes()).expect("write src");
    let out = child.wait_with_output().expect("wait clang");
    assert!(out.status.success(), "{clang} failed:\n{}", String::from_utf8_lossy(&out.stderr));
    let clang_ir = String::from_utf8(out.stdout).expect("utf8");
    let clang_syms = parse_ir_linkage(&clang_ir);

    let sm = SourceManager::new();
    let file = sm.add_virtual("sweep.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { std: Std::Cxx23, reflection: false, ..ParseOptions::default() };
    let mut tu =
        parse_tu(&sm, &interner, file, &engine, target.clone(), &opts, ConstexprLimits::default());
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "parse errors: {errors:?}");
    let cg_opts =
        CodegenOptions { source_filename: "sweep.cpp".to_owned(), ..CodegenOptions::default() };
    let m = emit(&mut tu.ast, &mut tu.oven, &target, &cg_opts).expect("codegen");
    let kiln_syms = parse_ir_linkage(&m.to_string());

    let mut compared = 0usize;
    let mut diffs = Vec::new();
    for (sym, &clang_internal) in &clang_syms {
        if sym.starts_with("_GLOBAL__")
            || sym.starts_with("__cxx_global_")
            || sym.starts_with("_ZGV")
        {
            continue;
        }
        match kiln_syms.get(sym) {
            Some(&kiln_internal) => {
                if kiln_internal != clang_internal {
                    diffs.push(format!(
                        "{sym}: kiln internal={kiln_internal}, {clang} internal={clang_internal}"
                    ));
                }
                compared += 1;
            }
            None if !clang_internal => {
                diffs.push(format!("{sym}: emitted external by {clang}, missing from kiln IR"));
            }
            None => {}
        }
    }
    assert!(compared > 0, "expected compared symbols against {clang}");
    assert!(
        diffs.is_empty(),
        "kiln vs {clang} IR linkage diffs ({compared} compared):\n{}",
        diffs.join("\n")
    );
}

fn extract_sym(s: &str) -> String {
    if let Some(quoted) = s.strip_prefix('"') {
        quoted.chars().take_while(|&c| c != '"').collect()
    } else {
        s.chars()
            .take_while(|&c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$'))
            .collect()
    }
}

const SWEEP_NO_REFLECT_SRC: &str = r#"
namespace {
  struct X { int v = 1; };
  template <class T> struct TT {};
  auto anon_lam = []() { return 1; };
  int anon_var = 5;
  struct NS { static inline auto nl = []() { return 4; }; };
}
static int static_obj = 7;
struct Ext { int v = 2; };
template <class T> struct ExtTT {};
int ext_obj = 8;

struct S {
  static inline auto ml = []() { return 1; };
  static constexpr auto cl = []() { return 2; };
};
template <class T> struct C {
  template <class U> static int mt(U) { return 1; }
};
template <class T> struct TS {
  static inline auto tl = []() { return 3; };
};
template <class T> struct Outer {
  template <class U> static inline int vt = 3;
};

template <class T> static int vt8 = 1;
template <> int vt8<char> = 2;
template <class T> static int vt8b = 1;
template <> static int vt8b<char> = 2;
template <class T> static int vt8c = 1;
template <> int vt8c<X> = 2;
template <class T> static int vt8d = 1;

X ext_x_obj;
extern "C" X extern_c_x_obj;
X extern_c_x_obj{};
template <class T> X rx(T) { return {}; }
auto deduced_x() { return X{}; }
auto el = []() { return 10; };
static auto sl = []() { return 11; };
inline auto inl_el = []() { return 12; };
struct { int k = 1; } ext_anon_obj;

template <class T> int f(T) { return 0; }
template <> int f<X>(X) { return 1; }
template <> int f<Ext>(Ext) { return 2; }
template <class T> int g(T) { return 3; }
template <class T> int vt = 10;
template <> int vt<X> = 20;
template <> int vt<Ext> = 30;
template <template <class> class T> int tt_f() { return 1; }
template <int *P> int nttp_ptr() { return *P; }
struct Holder { int *p; };
template <Holder H> int class_nttp_f() { return *H.p; }

int ext_fn() {
  static int stv = 1;
  struct LocC { int m() { return 1; } };
  auto bloc = []() { return 2; };
  return stv + LocC{}.m() + g(LocC{}) + g(bloc);
}
inline int inl_fn() {
  static int istv = 1;
  struct InlLocC { int m() { return 1; } };
  auto ibloc = []() { return 2; };
  return istv + InlLocC{}.m() + g(InlLocC{}) + g(ibloc);
}
static int int_fn() {
  static int sstv = 1;
  struct IntLocC { int m() { return 1; } };
  return sstv + IntLocC{}.m() + g(IntLocC{});
}
static inline int sinl_fn() {
  struct SInlLocC { int m() { return 1; } };
  return SInlLocC{}.m();
}

int entry() {
  return ext_fn() + inl_fn() + int_fn() + sinl_fn()
       + ext_x_obj.v + extern_c_x_obj.v + rx(1).v + deduced_x().v
       + el() + sl() + inl_el() + ext_anon_obj.k
       + f(X{}) + f(Ext{}) + g(X{}) + g(Ext{}) + g(anon_lam)
       + vt<X> + vt<Ext> + tt_f<TT>() + tt_f<ExtTT>()
       + nttp_ptr<&static_obj>() + nttp_ptr<&anon_var>() + nttp_ptr<&ext_obj>()
       + class_nttp_f<Holder{&static_obj}>() + class_nttp_f<Holder{&ext_obj}>()
       + C<decltype(S::ml)>::mt(1) + C<decltype(S::cl)>::mt(1)
       + C<decltype(TS<int>::tl)>::mt(1) + C<decltype(NS::nl)>::mt(1)
       + Outer<decltype(S::ml)>::vt<int> + Outer<decltype(NS::nl)>::vt<int>
       + g(S::ml) + g(NS::nl)
       + vt8<char> + vt8b<char> + vt8c<X> + vt8d<int>;
}
"#;

const SWEEP_REFLECT_SRC: &str = r#"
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
  template <class T>
  struct optional {
    T __val_{};
    bool __engaged_ = false;
    constexpr optional() = default;
    template <class U>
    constexpr optional(U&& v) : __val_(static_cast<U&&>(v)), __engaged_(true) {}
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
    struct data_member_options {
      struct name_type {
        bool __u8_ = false;
        const char8_t* __u8p_ = nullptr;
        decltype(sizeof 0) __u8n_ = 0;
        const char* __p_ = nullptr;
        decltype(sizeof 0) __n_ = 0;
        consteval name_type(const char* s) : __p_(s), __n_(__builtin_strlen(s)) {}
      };
      std::optional<name_type> name;
      std::optional<int> alignment;
      std::optional<int> bit_width;
      bool no_unique_address = false;
    };
    consteval info data_member_spec(info type, data_member_options options);
  }
}

namespace N {}
namespace al = N;
using EA = int;
struct ExtBase {};
namespace {
  struct X { int v = 1; };
  struct AB {};
  struct AD : ExtBase {};
  using AA = int;
  namespace Hidden {}
  namespace anon_al = N;
}
struct D : AB {};
struct ED : ExtBase {};
namespace al_hidden = Hidden;
template <std::meta::info I> int ri() { return 1; }

int reflect_entry() {
  constexpr auto dms_int = std::meta::data_member_spec(^^int, {.name = "a"});
  constexpr auto dms_x = std::meta::data_member_spec(^^X, {.name = "b"});
  constexpr auto b_d_ab = std::meta::bases_of(^^D, std::meta::access_context::unchecked())[0];
  constexpr auto b_ad_ext = std::meta::bases_of(^^AD, std::meta::access_context::unchecked())[0];
  constexpr auto b_ed_ext = std::meta::bases_of(^^ED, std::meta::access_context::unchecked())[0];
  return ri<^^::>() + ri<^^al>() + ri<^^anon_al>() + ri<^^al_hidden>()
       + ri<^^AA>() + ri<^^EA>() + ri<dms_int>() + ri<dms_x>()
       + ri<b_d_ab>() + ri<b_ad_ext>() + ri<b_ed_ext>();
}
"#;

#[test]
fn linkage_agrees_with_ir_sweep() {
    check_ir_agreement(SWEEP_NO_REFLECT_SRC, false);
    check_ir_agreement(SWEEP_REFLECT_SRC, true);
}

#[test]
fn linkage_sweep_matches_clang_ir() {
    check_ir_vs_clang(SWEEP_NO_REFLECT_SRC);
}

#[test]
fn tu_local_specialization_conformance_ir_sweep() {
    let src = include_str!(
        "../../../tests/conformance/basic.link/tu-local-specialization-linkage-ir.cpp"
    );
    check_ir_agreement(src, false);
    check_ir_vs_clang(src);
}

#[test]
fn lambda_decltype_var_init_linkage_sweep() {
    let src =
        include_str!("../../../tests/conformance/expr.prim.lambda/decltype-var-init-mangle-ir.cpp");
    check_ir_agreement(src, false);
    check_ir_vs_clang(src);
}

#[test]
fn var_template_decltype_resubst_linkage_sweep() {
    // Non-constexpr and constexpr variable templates with `decltype([]{})`
    // declared types: file-scope `gvt<int>`, `counter<int>`, and partial spec
    // `pv<int*>` must emit with `internal` linkage, while namespace-scope
    // `vt<int>` and `xvt<int>` claim their namespace lambda numbers so
    // subsequent `d1<int>` takes `UlvE0_`.
    let src = r"
namespace ns_def {
  template <class T> decltype([] { return 1; }) vt{};
  template <class T> auto d1 = decltype([] { return 9; }){};
}
template <class T> int ta_def() { return ns_def::d1<T>(); }
int use_ns_def() { return ns_def::vt<int>() + ta_def<int>(); }

namespace ns_ce {
  template <class T> constexpr decltype([] { return 4; }) xvt{};
  template <class T> auto d1 = decltype([] { return 9; }){};
}
int use_ns_ce() { return ns_ce::xvt<int>() + ns_ce::d1<int>(); }
int use_ns_ce_after() { return ns_ce::xvt<int>(); }

template <class T> decltype([] { return 1; }) gvt{};
template <class T> struct Box { int n = 0; };
template <class T> Box<decltype([] {})> counter{};
template <class T> int pv = 0;
template <class T> decltype([] { return 2; }) pv<T *>{};
template <class T> auto td = decltype([] { return 3; }){};
int use_filescope() { return gvt<int>() + counter<int>.n + pv<int *>() + td<int>(); }
";
    check_ir_agreement(src, false);
    check_ir_vs_clang(src);
}

fn emit_module_for_std(src: &str, std: Std) -> kiln_llvm::Module {
    let sm = SourceManager::new();
    let file = sm.add_virtual("var_spec.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { std, ..ParseOptions::default() };
    let mut tu =
        parse_tu(&sm, &interner, file, &engine, target.clone(), &opts, ConstexprLimits::default());
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "parse errors ({std:?}): {errors:?}");
    let cg_opts =
        CodegenOptions { source_filename: "var_spec.cpp".to_owned(), ..CodegenOptions::default() };
    emit(&mut tu.ast, &mut tu.oven, &target, &cg_opts).expect("codegen")
}

const VAR_SPEC_CXX20_SRC: &str = r"
template <class T> struct O {
  template <class U> static constexpr int v = 1;
  template <class U> static constexpr int v_unused = 1;
  template <class U> static constexpr int iv = 1;
  template <class U> static constexpr int iv_unused = 1;
  template <class U> static int m;
  template <class U> static const int cv = 1;
  template <class U> static int mv;
};
template <> template <> constexpr int O<char>::v<long> = 32;
template <> template <> constexpr int O<char>::v_unused<long> = 33;
template <> template <> inline constexpr int O<char>::iv<long> = 34;
template <> template <> inline constexpr int O<char>::iv_unused<long> = 35;
template <> template <> inline int O<char>::m<long> = 36;
template <> template <> const int O<char>::cv<long> = 37;
template <> template <> int O<char>::mv<long> = 38;
extern template struct O<char>;

struct S {
  template <class U> static constexpr int v = 1;
  template <class U> static constexpr int cwg = 1;
  template <> constexpr int cwg<long> = 39;
  template <> constexpr int cwg<short> = 40;
  template <> constexpr int cwg<double> = 41;
  template <class U> static constexpr int p = 1;
  template <class U> static constexpr int p<U *> = 42;
};
template <> constexpr int S::v<long> = 43;
template <> constexpr int S::cwg<double>;

template <class T> struct CwgO {
  template <class U> static constexpr int v = 1;
  template <> constexpr int v<long> = 44;
  template <> constexpr int v<short> = 45;
};
CwgO<char> cwgo;

template <class T> constexpr int g_c = 1;
template <> constexpr int g_c<int> = 46;
template <class T> constexpr int g_ic = 1;
template <> inline constexpr int g_ic<int> = 47;
template <> inline constexpr int g_ic<long> = 48;
template <class T> int g_i = 1;
template <> inline int g_i<int> = 49;

template <class T> struct M {
  static const int s;
  static const int ics;
  static int is;
};
template <> constexpr int M<char>::s = 50;
template <> inline constexpr int M<char>::ics = 51;
template <> inline int M<char>::is = 52;

template <class T> struct M2 { static constexpr int s = 1; };
template <> const int M2<char>::s = 53;

namespace {
  template <class T> struct AnonO { template <class U> static constexpr int v = 1; };
  template <> template <> constexpr int AnonO<char>::v<long> = 54;
}

const int *use_c() {
  static const int *ps[] = {
      &O<char>::v<long>, &O<char>::iv<long>, &O<char>::cv<long>,
      &S::v<long>, &S::cwg<long>, &S::p<int *>, &CwgO<char>::v<long>,
      &g_c<int>, &g_ic<int>, &M<char>::s, &M<char>::ics, &M2<char>::s,
      &AnonO<char>::v<long>,
  };
  return ps[0];
}
int *use_m() {
  static int *ps[] = {&O<char>::m<long>, &O<char>::mv<long>, &g_i<int>, &M<char>::is};
  return ps[0];
}
";

const VAR_SPEC_CXX14_SRC: &str = r"
template <class T> struct O { template <class U> static constexpr int v = 1; };
template <> template <> constexpr int O<char>::v<long> = 32;
struct S { template <class U> static constexpr int v = 1; };
template <> constexpr int S::v<long> = 33;
template <class T> struct M { static const int s; };
template <> constexpr int M<char>::s = 34;
const int *use() { return &O<char>::v<long> + (&S::v<long> - &M<char>::s); }
";

#[test]
fn constexpr_static_member_var_template_spec_ir_linkage() {
    use kiln_llvm::Linkage as LlvmLinkage;

    // [dcl.constexpr]/1, [dcl.inline], [temp.expl.spec] (WP-4071):
    // Verify exact LLVM IR linkage and COMDAT placement across C++20 and C++14
    // for constexpr static member variable-template explicit/partial
    // specializations and all sibling forms.
    check_ir_agreement(VAR_SPEC_CXX20_SRC, false);

    let m20 = emit_module_for_std(VAR_SPEC_CXX20_SRC, Std::Cxx20);
    let expect_global = |m: &kiln_llvm::Module, sym: &str, linkage: LlvmLinkage, comdat: bool| {
        let g = m.get_global(sym).unwrap_or_else(|| panic!("expected global {sym} to be emitted"));
        let gv = m.global(g);
        assert!(gv.initializer().is_some(), "expected {sym} to be a definition, not a declaration");
        assert_eq!(gv.linkage, linkage, "wrong linkage for {sym}");
        assert_eq!(gv.comdat.is_some(), comdat, "wrong comdat presence for {sym}");
    };
    let expect_omitted = |m: &kiln_llvm::Module, sym: &str| {
        assert!(m.get_global(sym).is_none(), "expected unused discardable {sym} to be omitted");
    };

    // Out-of-class constexpr static member var-template explicit specs: weak_odr + comdat
    // (emitted even when unused for declaration-only / C++14 TUs, matching GCC 16).
    expect_global(&m20, "_ZN1OIcE1vIlEE", LlvmLinkage::WeakOdr, true);
    expect_global(&m20, "_ZN1OIcE8v_unusedIlEE", LlvmLinkage::WeakOdr, true);
    expect_global(&m20, "_ZN1S1vIlEE", LlvmLinkage::WeakOdr, true);

    // Explicit `inline constexpr` and `inline` specs: linkonce_odr + comdat (discardable).
    expect_global(&m20, "_ZN1OIcE2ivIlEE", LlvmLinkage::LinkOnceOdr, true);
    expect_omitted(&m20, "_ZN1OIcE9iv_unusedIlEE");
    expect_global(&m20, "_ZN1OIcE1mIlEE", LlvmLinkage::LinkOnceOdr, true);

    // In-class CWG 727 constexpr explicit/partial specs: linkonce_odr + comdat (discardable),
    // promoted to weak_odr + comdat by an out-of-line redundant redeclaration.
    expect_global(&m20, "_ZN1S3cwgIlEE", LlvmLinkage::LinkOnceOdr, true);
    expect_omitted(&m20, "_ZN1S3cwgIsEE");
    expect_global(&m20, "_ZN1S3cwgIdEE", LlvmLinkage::WeakOdr, true);
    expect_global(&m20, "_ZN1S1pIPiEE", LlvmLinkage::LinkOnceOdr, true);
    expect_global(&m20, "_ZN4CwgOIcE1vIlEE", LlvmLinkage::LinkOnceOdr, true);
    expect_omitted(&m20, "_ZN4CwgOIcE1vIsEE");

    // Non-constexpr const and mutable member var-template explicit specs: strong external, no comdat.
    expect_global(&m20, "_ZN1OIcE2cvIlEE", LlvmLinkage::External, false);
    expect_global(&m20, "_ZN1OIcE2mvIlEE", LlvmLinkage::External, false);

    // Non-member var-template explicit specs: constexpr alone is NOT inline; inline/inline constexpr ARE.
    expect_global(&m20, "_Z3g_cIiE", LlvmLinkage::External, false);
    expect_global(&m20, "_Z4g_icIiE", LlvmLinkage::LinkOnceOdr, true);
    expect_omitted(&m20, "_Z4g_icIlE");
    expect_global(&m20, "_Z3g_iIiE", LlvmLinkage::LinkOnceOdr, true);

    // Static data member explicit specs.
    expect_global(&m20, "_ZN1MIcE1sE", LlvmLinkage::WeakOdr, true);
    expect_global(&m20, "_ZN1MIcE3icsE", LlvmLinkage::LinkOnceOdr, true);
    expect_global(&m20, "_ZN1MIcE2isE", LlvmLinkage::LinkOnceOdr, true);
    expect_global(&m20, "_ZN2M2IcE1sE", LlvmLinkage::External, false);

    // Anonymous-namespace constexpr static member var-template explicit spec: internal, no comdat.
    expect_global(&m20, "_ZN12_GLOBAL__N_15AnonOIcE1vIlEE", LlvmLinkage::Internal, false);

    // C++14: constexpr static data members are NOT implicitly inline -> strong external, no comdat.
    let m14 = emit_module_for_std(VAR_SPEC_CXX14_SRC, Std::Cxx14);
    expect_global(&m14, "_ZN1OIcE1vIlEE", LlvmLinkage::External, false);
    expect_global(&m14, "_ZN1S1vIlEE", LlvmLinkage::External, false);
    expect_global(&m14, "_ZN1MIcE1sE", LlvmLinkage::External, false);
}
