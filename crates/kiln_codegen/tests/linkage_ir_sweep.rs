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
use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed, parse_tu};
use kiln_pp::{ModuleOptions, PpOptions, Preprocessor};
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IrSymKind {
    ExternalDef,
    LinkOnceOdrDef,
    WeakOdrDef,
    InternalDef,
    Decl,
}

fn parse_ir_sym_kinds(ir: &str) -> BTreeMap<String, IrSymKind> {
    let mut out = BTreeMap::new();
    for line in ir.lines() {
        if let Some(rest) = line.strip_prefix("define ") {
            let kind = if rest.starts_with("internal ") || rest.starts_with("private ") {
                IrSymKind::InternalDef
            } else if rest.starts_with("linkonce_odr ") {
                IrSymKind::LinkOnceOdrDef
            } else if rest.starts_with("weak_odr ") {
                IrSymKind::WeakOdrDef
            } else {
                IrSymKind::ExternalDef
            };
            if let Some(at) = rest.find('@') {
                out.insert(extract_sym(&rest[at + 1..]), kind);
            }
        } else if let Some(rest) = line.strip_prefix("declare ")
            && let Some(at) = rest.find('@')
        {
            out.insert(extract_sym(&rest[at + 1..]), IrSymKind::Decl);
        }
    }
    out
}

fn emit_module_ir(src: &str, filename: &str, modules: &[(&str, &str)]) -> String {
    let sm = SourceManager::new();
    let file = sm.add_virtual(filename, src.to_owned()).expect("location space");
    let mut module_buffers = Vec::new();
    for &(name, text) in modules {
        let f = sm.add_virtual(&format!("{name}.cppm"), text.to_owned()).expect("location space");
        module_buffers.push((name.to_owned(), f));
    }
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { std: Std::Cxx20, ..ParseOptions::default() };
    let mut ppo = PpOptions::new(opts.std);
    ppo.modules = Some(ModuleOptions { module_buffers, ..ModuleOptions::default() });
    let mut pp = Preprocessor::new(&sm, &engine, &interner, ppo);
    pp.enter_main_file(file);
    let (mut tu, _pp) = parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        target.clone(),
        &opts,
        ConstexprLimits::default(),
    );
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "{filename} parse errors: {errors:?}");
    let cg_opts =
        CodegenOptions { source_filename: filename.to_owned(), ..CodegenOptions::default() };
    emit(&mut tu.ast, &mut tu.oven, &target, &cg_opts).expect("codegen").to_string()
}

const MODULE_SPEC_IFACE_SRC: &str = r"
export module m_spec;

export template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    int k() { return 5; }
    inline int ki() { return 6; }
    template <class V> int tm() { return 7; }
    template <class U2> struct J {};
    template <> struct J<double> {
      int nested_k() { return 8; }
    };
  };
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return 2; }
};
export O<short>::I<int> pre_oi;
export O<short> pre_o;

export template <class T> struct E {
  template <class U> struct I {};
  template <> struct I<int> {
    int k() { return 9; }
  };
};
export template struct E<char>;

export template <class T> struct S {
  int f() { return 1; }
  int g() { return 2; }
};
template <> int S<int>::f() { return 20; }
template <> inline int S<int>::g() { return 21; }

export template <class T> struct C {
  int a() { return 1; }
};
export template <> struct C<int> {
  int in_class() { return 30; }
  inline int in_class_inline() { return 31; }
  int out_of_line();
};
int C<int>::out_of_line() { return 32; }

export template <class T> int ft() { return 40; }
template <> int ft<int>() { return 41; }
template <> inline int ft<double>() { return 42; }

export struct A {
  template <class U> int mt() { return 50; }
  template <> int mt<int>() { return 51; }
  template <> inline int mt<double>() { return 52; }
  template <class U> struct MC {
    int f() { return 60; }
  };
  template <> struct MC<int> {
    int f() { return 61; }
    inline int fi() { return 62; }
  };
};
";

const MODULE_SPEC_IMPORTER_SRC: &str = r"
import m_spec;

int use_specs() {
  int r = 0;
  O<char>::I<int> oi;
  O<char>::I<int>::J<double> oij;
  O<char> oc;
  r += oi.k() + oi.ki() + oi.tm<int>() + oij.nested_k() + oc.mt<int>();
  r += pre_oi.k() + pre_o.mt<int>();
  E<char>::I<int> ei;
  r += ei.k();
  S<int> si;
  S<long> sl;
  r += si.f() + si.g() + sl.f();
  C<int> ci;
  r += ci.in_class() + ci.in_class_inline() + ci.out_of_line();
  r += ft<int>() + ft<double>() + ft<long>();
  A a;
  A::MC<int> amci;
  A::MC<long> amcl;
  r += a.mt<int>() + a.mt<double>() + a.mt<long>() + amci.f() + amci.fi() + amcl.f();
  return r;
}
";

#[test]
fn named_module_class_scope_and_explicit_spec_linkage() {
    // WP-4056: named-module linkage for instantiated class-scope explicit
    // specializations (must be `linkonce_odr` in importers and `weak_odr`
    // under explicit instantiation definition) and non-inline explicit
    // specializations (must be `external` in the module unit and `declare`
    // in importers).
    let iface_ir = emit_module_ir(MODULE_SPEC_IFACE_SRC, "m_spec.cppm", &[]);
    let iface_syms = parse_ir_sym_kinds(&iface_ir);
    for (sym, expected) in [
        ("_ZNW6m_spec1SIiE1fEv", IrSymKind::ExternalDef),
        ("_ZNW6m_spec1CIiE8in_classEv", IrSymKind::ExternalDef),
        ("_ZNW6m_spec1CIiE11out_of_lineEv", IrSymKind::ExternalDef),
        ("_ZW6m_spec2ftIiEiv", IrSymKind::ExternalDef),
        ("_ZNW6m_spec1A2mtIiEEiv", IrSymKind::ExternalDef),
        ("_ZNW6m_spec1A2MCIiE1fEv", IrSymKind::ExternalDef),
        ("_ZNW6m_spec1EIcE1IIiE1kEv", IrSymKind::WeakOdrDef),
    ] {
        assert_eq!(
            iface_syms.get(sym).copied(),
            Some(expected),
            "module interface linkage mismatch for {sym}\nIR:\n{iface_ir}"
        );
    }

    let imp_ir = emit_module_ir(
        MODULE_SPEC_IMPORTER_SRC,
        "importer.cpp",
        &[("m_spec", MODULE_SPEC_IFACE_SRC)],
    );
    let imp_syms = parse_ir_sym_kinds(&imp_ir);
    for (sym, expected) in [
        // Instantiated class-scope explicit specializations -> linkonce_odr
        ("_ZNW6m_spec1OIcE1IIiE1kEv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1OIcE1IIiE2kiEv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1OIcE1IIiE2tmIiEEiv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1OIcE1IIiE1JIdE8nested_kEv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1OIcE2mtIiEEiv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1OIsE1IIiE1kEv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1OIsE2mtIiEEiv", IrSymKind::LinkOnceOdrDef),
        // Explicit instantiation definition in module -> declare
        ("_ZNW6m_spec1EIcE1IIiE1kEv", IrSymKind::Decl),
        // Non-inline explicit specializations in module -> declare
        ("_ZNW6m_spec1SIiE1fEv", IrSymKind::Decl),
        ("_ZNW6m_spec1CIiE8in_classEv", IrSymKind::Decl),
        ("_ZNW6m_spec1CIiE11out_of_lineEv", IrSymKind::Decl),
        ("_ZW6m_spec2ftIiEiv", IrSymKind::Decl),
        ("_ZNW6m_spec1A2mtIiEEiv", IrSymKind::Decl),
        ("_ZNW6m_spec1A2MCIiE1fEv", IrSymKind::Decl),
        // Inline explicit specializations & implicit instantiations -> linkonce_odr
        ("_ZNW6m_spec1SIiE1gEv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1SIlE1fEv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1CIiE15in_class_inlineEv", IrSymKind::LinkOnceOdrDef),
        ("_ZW6m_spec2ftIdEiv", IrSymKind::LinkOnceOdrDef),
        ("_ZW6m_spec2ftIlEiv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1A2mtIdEEiv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1A2mtIlEEiv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1A2MCIiE2fiEv", IrSymKind::LinkOnceOdrDef),
        ("_ZNW6m_spec1A2MCIlE1fEv", IrSymKind::LinkOnceOdrDef),
    ] {
        assert_eq!(
            imp_syms.get(sym).copied(),
            Some(expected),
            "importer linkage mismatch for {sym}\nIR:\n{imp_ir}"
        );
    }
}

fn emit_cpp_ir_compat(src: &str, clang_compat: u32) -> String {
    let sm = SourceManager::new();
    let file = sm.add_virtual("compat.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine =
        DiagEngine::new(&sm, &DiagOptions { clang_compat, ..DiagOptions::default() }, sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { std: Std::Cxx20, clang_compat, ..ParseOptions::default() };
    let mut tu =
        parse_tu(&sm, &interner, file, &engine, target.clone(), &opts, ConstexprLimits::default());
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "compat={clang_compat} parse errors: {errors:?}");
    let cg_opts = CodegenOptions {
        source_filename: "compat.cpp".to_owned(),
        clang_compat,
        ..CodegenOptions::default()
    };
    emit(&mut tu.ast, &mut tu.oven, &target, &cg_opts).expect("codegen").to_string()
}

/// WP-4056 r2: class-scope function/variable template explicit specializations
/// under `extern template` / `template struct` across clang 22 and clang 19
/// compat levels, plus precompleted nested dynamic class vtables.
#[test]
fn class_scope_explicit_inst_compat_levels() {
    let extern_src = r"
template <class T> struct O {
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return 2; }
  template <class U> struct I {};
  template <> struct I<int> {
    int k() { return 5; }
    struct N { virtual T f() { return T(1); } };
  };
};
template <class T> struct Q {
  template <class U> static inline int iv = 1;
  template <> inline int iv<int> = 5;
};
static_assert(sizeof(O<short>::I<int>::N) > 0);
extern template struct O<short>;
extern template struct Q<short>;
int use() {
  O<short> o;
  O<short>::I<int> i;
  O<short>::I<int>::N n;
  return o.mt<int>() + i.k() + n.f() + *&Q<short>::iv<int>;
}
";
    let ir22 = emit_cpp_ir_compat(extern_src, 22);
    let syms22 = parse_ir_sym_kinds(&ir22);
    assert_eq!(syms22.get("_ZN1OIsE2mtIiEEiv").copied(), Some(IrSymKind::LinkOnceOdrDef));
    assert_eq!(syms22.get("_ZN1OIsE1IIiE1kEv").copied(), Some(IrSymKind::Decl));
    assert_eq!(syms22.get("_ZN1OIsE1IIiE1N1fEv").copied(), Some(IrSymKind::Decl));
    assert!(
        ir22.contains("@_ZTVN1OIsE1IIiE1NE = linkonce_odr"),
        "expected linkonce_odr vtable at compat=22:\n{ir22}"
    );
    assert!(
        ir22.contains("@_ZN1QIsE2ivIiEE = linkonce_odr"),
        "expected linkonce_odr var spec at compat=22:\n{ir22}"
    );

    let ir19 = emit_cpp_ir_compat(extern_src, 19);
    let syms19 = parse_ir_sym_kinds(&ir19);
    assert_eq!(syms19.get("_ZN1OIsE2mtIiEEiv").copied(), Some(IrSymKind::Decl));
    assert_eq!(syms19.get("_ZN1OIsE1IIiE1kEv").copied(), Some(IrSymKind::Decl));
    assert!(
        ir19.contains("@_ZTVN1OIsE1IIiE1NE = linkonce_odr"),
        "expected linkonce_odr vtable at compat=19:\n{ir19}"
    );
    assert!(
        ir19.contains("@_ZN1QIsE2ivIiEE = linkonce_odr"),
        "expected linkonce_odr var spec at compat=19:\n{ir19}"
    );

    let def_only_src = r"
template <class T> struct O {
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return 2; }
  template <class U> struct I {};
  template <> struct I<int> { int k() { return 5; } };
};
template <class T> struct Q {
  template <class U> static inline int iv = 1;
  template <> inline int iv<int> = 5;
};
template struct O<short>;
template struct Q<short>;
";
    let def22 = emit_cpp_ir_compat(def_only_src, 22);
    let dsyms22 = parse_ir_sym_kinds(&def22);
    assert_eq!(dsyms22.get("_ZN1OIsE2mtIiEEiv").copied(), None);
    assert_eq!(dsyms22.get("_ZN1OIsE1IIiE1kEv").copied(), Some(IrSymKind::WeakOdrDef));
    assert!(!def22.contains("@_ZN1QIsE2ivIiEE"), "var spec must not emit unused at compat=22");

    let def19 = emit_cpp_ir_compat(def_only_src, 19);
    let dsyms19 = parse_ir_sym_kinds(&def19);
    assert_eq!(dsyms19.get("_ZN1OIsE2mtIiEEiv").copied(), Some(IrSymKind::WeakOdrDef));
    assert_eq!(dsyms19.get("_ZN1OIsE1IIiE1kEv").copied(), Some(IrSymKind::WeakOdrDef));
    assert!(!def19.contains("@_ZN1QIsE2ivIiEE"), "var spec must not emit unused at compat=19");
}

#[test]
fn class_scope_spec_out_of_class_members_and_key_function() {
    // Out-of-class non-virtual method and static data members (both initialized
    // and zero-initialized) of an instantiated class-scope explicit
    // specialization are ordinary strong definitions ([temp.expl.spec]/5).
    let out_of_class_src = r"
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    int nf();
    static int sd;
    static int sd0;
  };
};
int O<char>::I<int>::nf() { return 3; }
int O<char>::I<int>::sd = 4;
int O<char>::I<int>::sd0;
";
    for compat in [19, 22] {
        let ir = emit_cpp_ir_compat(out_of_class_src, compat);
        let syms = parse_ir_sym_kinds(&ir);
        assert_eq!(syms.get("_ZN1OIcE1IIiE2nfEv").copied(), Some(IrSymKind::ExternalDef));
        assert!(
            ir.contains("@_ZN1OIcE1IIiE2sdE = dso_local global i32 4"),
            "expected strong initialized static data member at compat={compat}:\n{ir}"
        );
        assert!(
            ir.contains("@_ZN1OIcE1IIiE3sd0E = dso_local global i32 0"),
            "expected strong zero-initialized static data member at compat={compat}:\n{ir}"
        );
    }

    // Key function of an instantiated class-scope explicit specialization:
    // defining TU emits kf, vtable, and RTTI strongly; non-defining TU only
    // references the vtable externally.
    let kf_def_src = r"
template <class T> struct O {
  template <class U> struct I { virtual ~I() {} };
  template <> struct I<int> {
    virtual int kf();
    virtual int inl() { return 2; }
  };
};
int O<char>::I<int>::kf() { return 1; }
int use() { O<char>::I<int> a; O<char>::I<int>* p = &a; return p->kf() + p->inl(); }
";
    let kf_use_src = r"
template <class T> struct O {
  template <class U> struct I { virtual ~I() {} };
  template <> struct I<int> {
    virtual int kf();
    virtual int inl() { return 2; }
  };
};
int use() { O<char>::I<int> a; O<char>::I<int>* p = &a; return p->kf() + p->inl(); }
";
    for compat in [19, 22] {
        let def_ir = emit_cpp_ir_compat(kf_def_src, compat);
        let def_syms = parse_ir_sym_kinds(&def_ir);
        assert_eq!(def_syms.get("_ZN1OIcE1IIiE2kfEv").copied(), Some(IrSymKind::ExternalDef));
        assert_eq!(def_syms.get("_ZN1OIcE1IIiE3inlEv").copied(), Some(IrSymKind::LinkOnceOdrDef));
        assert!(
            def_ir.contains("@_ZTVN1OIcE1IIiEE = dso_local unnamed_addr constant"),
            "expected strong vtable at compat={compat}:\n{def_ir}"
        );
        assert!(
            def_ir.contains("@_ZTIN1OIcE1IIiEE = dso_local constant"),
            "expected strong typeinfo at compat={compat}:\n{def_ir}"
        );
        assert!(
            def_ir.contains("@_ZTSN1OIcE1IIiEE = dso_local constant"),
            "expected strong typeinfo name at compat={compat}:\n{def_ir}"
        );

        let use_ir = emit_cpp_ir_compat(kf_use_src, compat);
        let use_syms = parse_ir_sym_kinds(&use_ir);
        assert_eq!(use_syms.get("_ZN1OIcE1IIiE2kfEv").copied(), None);
        assert_eq!(use_syms.get("_ZN1OIcE1IIiE3inlEv").copied(), None);
        assert!(
            use_ir.contains("@_ZTVN1OIcE1IIiEE = external unnamed_addr constant"),
            "expected external vtable decl in non-defining TU at compat={compat}:\n{use_ir}"
        );
    }
}

fn emit_cpp_ir_full(
    src: &str,
    std: Std,
    clang_compat: u32,
    arch: Arch,
    vis: kiln_llvm::Visibility,
) -> String {
    let sm = SourceManager::new();
    let file = sm.add_virtual("matrix.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine =
        DiagEngine::new(&sm, &DiagOptions { clang_compat, ..DiagOptions::default() }, sink.clone());
    let target = Target::for_arch(arch);
    let opts = ParseOptions { std, clang_compat, ..ParseOptions::default() };
    let mut tu =
        parse_tu(&sm, &interner, file, &engine, target.clone(), &opts, ConstexprLimits::default());
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(
        errors.is_empty(),
        "std={std:?} compat={clang_compat} arch={arch:?} parse errors: {errors:?}"
    );
    let cg_opts = CodegenOptions {
        source_filename: "matrix.cpp".to_owned(),
        clang_compat,
        visibility: vis,
        type_visibility: vis,
        ..CodegenOptions::default()
    };
    emit(&mut tu.ast, &mut tu.oven, &target, &cg_opts).expect("codegen").to_string()
}

fn find_ir_line<'a>(ir: &'a str, sym: &str) -> Option<&'a str> {
    let pat_global = format!("@{sym} =");
    let pat_fn = format!("@{sym}(");
    ir.lines().find(|l| {
        l.starts_with(&pat_global)
            || ((l.starts_with("define ") || l.starts_with("declare ")) && l.contains(&pat_fn))
    })
}

const CLASS_SCOPE_MATRIX_CORE_SRC: &str = r"
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    static int sdm;
    static int sdm0;
    int f();
    int inl_def() { return 10; }
    inline int expl_inl();
    I();
    ~I();
    operator int() const;
    enum class E : int;
    struct N {
      static int n;
      int g();
      N();
      ~N();
      virtual int nv();
      struct Deep {
        static int d;
        int h();
      };
    };
    struct OutN;
    template <class V> struct M {
      static int ms;
      int mf();
      int minl() { return 1; }
    };
    friend int fr(I const& x) { return x.val; }
    int val;
  };
};
enum class O<char>::I<int>::E : int { A = 5 };
struct O<char>::I<int>::OutN {
  static int on;
  int og();
  virtual int ov();
};
int O<char>::I<int>::sdm = 1;
int O<char>::I<int>::sdm0;
int O<char>::I<int>::f() { return 2; }
inline int O<char>::I<int>::expl_inl() { return 11; }
O<char>::I<int>::I() = default;
O<char>::I<int>::~I() = default;
O<char>::I<int>::operator int() const { return val + static_cast<int>(E::A); }
int O<char>::I<int>::N::n = 3;
int O<char>::I<int>::N::g() { return 4; }
O<char>::I<int>::N::N() = default;
O<char>::I<int>::N::~N() = default;
int O<char>::I<int>::N::nv() { return 12; }
int O<char>::I<int>::N::Deep::d = 5;
int O<char>::I<int>::N::Deep::h() { return 6; }
int O<char>::I<int>::OutN::on = 7;
int O<char>::I<int>::OutN::og() { return 8; }
int O<char>::I<int>::OutN::ov() { return 9; }
template <> int O<char>::I<int>::M<long>::ms = 20;
template <> int O<char>::I<int>::M<long>::mf() { return 21; }

template <class T> struct X {};
template <> struct X<int> {
  static int xs;
  int xf();
};
int X<int>::xs = 30;
int X<int>::xf() { return 31; }

int use_all() {
  O<char>::I<int> a;
  a.val = 1;
  O<char>::I<int>::N n;
  O<char>::I<int>::OutN outn;
  O<char>::I<int>::M<long> m;
  return a.inl_def() + a.expl_inl() + fr(a) + n.nv() + outn.ov() + m.minl();
}
";

const CLASS_SCOPE_EXPL_BEFORE_OUTN_SRC: &str = r"
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    int inl() { return 1; }
    int ool();
    struct OutN;
  };
};
template struct O<char>;
struct O<char>::I<int>::OutN { int og(); };
int O<char>::I<int>::ool() { return 2; }
int O<char>::I<int>::OutN::og() { return 3; }
";

const CLASS_SCOPE_EXPL_AFTER_NO_OUTN_SRC: &str = r"
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    int inl() { return 1; }
    int ool();
    struct N { int g(); int ninl() { return 4; } };
  };
};
int O<char>::I<int>::ool() { return 2; }
int O<char>::I<int>::N::g() { return 3; }
template struct O<char>;
";

const CLASS_SCOPE_EXTERN_TMPL_SRC: &str = r"
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    int inl() { return 1; }
    int ool();
  };
};
extern template struct O<char>;
int O<char>::I<int>::ool() { return 2; }
int use() { O<char>::I<int> a; return a.inl() + a.ool(); }
";

#[test]
fn class_scope_spec_out_of_line_member_matrix() {
    // WP-4138: full matrix of out-of-line member definitions of instantiated
    // class-scope explicit specializations across x86_64/aarch64 and compat 19/22.
    for arch in [Arch::X86_64, Arch::AArch64] {
        for compat in [19, 22] {
            let ir = emit_cpp_ir_full(
                CLASS_SCOPE_MATRIX_CORE_SRC,
                Std::Cxx20,
                compat,
                arch,
                kiln_llvm::Visibility::Default,
            );
            let syms = parse_ir_sym_kinds(&ir);
            for fn_sym in [
                "_ZN1OIcE1IIiE1fEv",
                "_ZN1OIcE1IIiEC2Ev",
                "_ZN1OIcE1IIiED2Ev",
                "_ZNK1OIcE1IIiEcviEv",
                "_ZN1OIcE1IIiE1N1gEv",
                "_ZN1OIcE1IIiE1NC2Ev",
                "_ZN1OIcE1IIiE1ND2Ev",
                "_ZN1OIcE1IIiE1N2nvEv",
                "_ZN1OIcE1IIiE1N4Deep1hEv",
                "_ZN1OIcE1IIiE4OutN2ogEv",
                "_ZN1OIcE1IIiE4OutN2ovEv",
                "_ZN1OIcE1IIiE1MIlE2mfEv",
                "_ZN1XIiE2xfEv",
            ] {
                assert_eq!(
                    syms.get(fn_sym).copied(),
                    Some(IrSymKind::ExternalDef),
                    "{fn_sym} arch={arch:?} compat={compat}\n{ir}"
                );
            }
            for fn_sym in [
                "_ZN1OIcE1IIiE7inl_defEv",
                "_ZN1OIcE1IIiE8expl_inlEv",
                "_Z2frRKN1OIcE1IIiEE",
                "_ZN1OIcE1IIiE1MIlE4minlEv",
            ] {
                assert_eq!(
                    syms.get(fn_sym).copied(),
                    Some(IrSymKind::LinkOnceOdrDef),
                    "{fn_sym} arch={arch:?} compat={compat}\n{ir}"
                );
            }
            for (g, val) in [
                ("_ZN1OIcE1IIiE3sdmE", "i32 1"),
                ("_ZN1OIcE1IIiE4sdm0E", "i32 0"),
                ("_ZN1OIcE1IIiE1N1nE", "i32 3"),
                ("_ZN1OIcE1IIiE1N4Deep1dE", "i32 5"),
                ("_ZN1OIcE1IIiE4OutN2onE", "i32 7"),
                ("_ZN1OIcE1IIiE1MIlE2msE", "i32 20"),
                ("_ZN1XIiE2xsE", "i32 30"),
            ] {
                let line = find_ir_line(&ir, g).unwrap_or_else(|| panic!("missing {g}\n{ir}"));
                assert!(
                    line.contains(&format!("= dso_local global {val}")),
                    "expected strong global for {g} (arch={arch:?} compat={compat}): {line}"
                );
            }
            assert!(
                find_ir_line(&ir, "_ZTVN1OIcE1IIiE4OutNE")
                    .is_some_and(|l| l.contains("= dso_local unnamed_addr constant")),
                "expected strong OutN vtable (arch={arch:?} compat={compat})\n{ir}"
            );
            assert!(
                find_ir_line(&ir, "_ZTVN1OIcE1IIiE1NE")
                    .is_some_and(|l| l.contains("= linkonce_odr dso_local unnamed_addr constant")),
                "expected linkonce_odr N vtable (arch={arch:?} compat={compat})\n{ir}"
            );
        }
    }
}

#[test]
fn class_scope_spec_explicit_and_extern_inst_matrix() {
    for arch in [Arch::X86_64, Arch::AArch64] {
        for compat in [19, 22] {
            let ir_b = emit_cpp_ir_full(
                CLASS_SCOPE_EXPL_BEFORE_OUTN_SRC,
                Std::Cxx20,
                compat,
                arch,
                kiln_llvm::Visibility::Default,
            );
            let sb = parse_ir_sym_kinds(&ir_b);
            assert_eq!(sb.get("_ZN1OIcE1IIiE3inlEv").copied(), Some(IrSymKind::WeakOdrDef));
            assert_eq!(sb.get("_ZN1OIcE1IIiE3oolEv").copied(), Some(IrSymKind::ExternalDef));
            assert_eq!(sb.get("_ZN1OIcE1IIiE4OutN2ogEv").copied(), Some(IrSymKind::ExternalDef));

            let ir_a = emit_cpp_ir_full(
                CLASS_SCOPE_EXPL_AFTER_NO_OUTN_SRC,
                Std::Cxx20,
                compat,
                arch,
                kiln_llvm::Visibility::Default,
            );
            let sa = parse_ir_sym_kinds(&ir_a);
            assert_eq!(sa.get("_ZN1OIcE1IIiE3inlEv").copied(), Some(IrSymKind::WeakOdrDef));
            assert_eq!(sa.get("_ZN1OIcE1IIiE1N4ninlEv").copied(), Some(IrSymKind::WeakOdrDef));
            assert_eq!(sa.get("_ZN1OIcE1IIiE3oolEv").copied(), Some(IrSymKind::ExternalDef));
            assert_eq!(sa.get("_ZN1OIcE1IIiE1N1gEv").copied(), Some(IrSymKind::ExternalDef));

            let ir_e = emit_cpp_ir_full(
                CLASS_SCOPE_EXTERN_TMPL_SRC,
                Std::Cxx20,
                compat,
                arch,
                kiln_llvm::Visibility::Default,
            );
            let se = parse_ir_sym_kinds(&ir_e);
            assert_eq!(se.get("_ZN1OIcE1IIiE3oolEv").copied(), Some(IrSymKind::ExternalDef));
            assert_eq!(se.get("_ZN1OIcE1IIiE3inlEv").copied(), Some(IrSymKind::Decl));
        }
    }
}

#[test]
fn class_scope_spec_constexpr_static_redecl() {
    // WP-4138 (1) + WP-4159: C++14 out-of-line `constexpr` static data member
    // redeclaration of a class-scope explicit specialization (or of a nested
    // class defined out-of-line) emits strong `dso_local constant`; for an
    // implicitly instantiated nested class `N`, `constexpr int
    // O<char>::I<int>::N::nc;` without an initializer is an explicit member
    // specialization declaration rejected by clang-19 and clang-22 in C++14
    // (tested in `class-scope-nested-static-member-spec-cxx14-errors.cpp`).
    // C++17/20 redundant redeclaration after use emits `linkonce_odr`
    // (matching clang-19 & clang-22).
    let cxx14_src = r"
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    static constexpr int c = 42;
    struct Ool;
  };
};
struct O<char>::I<int>::Ool { static constexpr int nc = 7; };
constexpr int O<char>::I<int>::c;
constexpr int O<char>::I<int>::Ool::nc;

template <class T> struct X {};
template <> struct X<int> { static constexpr int xc = 100; };
constexpr int X<int>::xc;
";
    let cxx17_src = r"
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> { static constexpr int c = 42; };
};
int use() { return O<char>::I<int>::c; }
constexpr int O<char>::I<int>::c;

template <class T> struct X {};
template <> struct X<int> { static constexpr int xc = 100; };
constexpr int X<int>::xc;
";
    for arch in [Arch::X86_64, Arch::AArch64] {
        for compat in [19, 22] {
            let ir14 = emit_cpp_ir_full(
                cxx14_src,
                Std::Cxx14,
                compat,
                arch,
                kiln_llvm::Visibility::Default,
            );
            for (sym, val) in [
                ("_ZN1OIcE1IIiE1cE", "42"),
                ("_ZN1OIcE1IIiE3Ool2ncE", "7"),
                ("_ZN1XIiE2xcE", "100"),
            ] {
                let line =
                    find_ir_line(&ir14, sym).unwrap_or_else(|| panic!("missing {sym}\n{ir14}"));
                assert!(
                    line.contains(&format!("= dso_local constant i32 {val}")),
                    "C++14 strong constant expected for {sym} (arch={arch:?} compat={compat}): {line}"
                );
            }

            for std in [Std::Cxx17, Std::Cxx20] {
                let ir =
                    emit_cpp_ir_full(cxx17_src, std, compat, arch, kiln_llvm::Visibility::Default);
                let c_line = find_ir_line(&ir, "_ZN1OIcE1IIiE1cE")
                    .unwrap_or_else(|| panic!("missing c ({std:?})\n{ir}"));
                assert!(
                    c_line.contains("= linkonce_odr dso_local constant i32 42"),
                    "{std:?} linkonce_odr expected for c (arch={arch:?} compat={compat}): {c_line}"
                );
                let xc_line = find_ir_line(&ir, "_ZN1XIiE2xcE")
                    .unwrap_or_else(|| panic!("missing xc ({std:?})\n{ir}"));
                assert!(
                    xc_line.contains("= weak_odr dso_local constant i32 100"),
                    "{std:?} weak_odr expected for xc (arch={arch:?} compat={compat}): {xc_line}"
                );
            }
        }
    }
}

const CLASS_SCOPE_HIDDEN_VIS_TPL: &str = r#"
struct __attribute__((visibility("hidden"))) H {};
template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    static int sdm;
    int f();
    I();
    struct N {
      static int n;
      int g();
      N();
      __attribute__((visibility("default"))) static int n_in;
      __attribute__((visibility("default"))) int g_in();
      struct Deep {
        static int d;
        int h();
      };
      struct OutDeep;
    };
    struct OutN;
  };
};
struct O<H>::I<int>::OutN {
  static int on;
  int og();
};
struct ATTR O<H>::I<int>::N::OutDeep {
  static int od;
  virtual void vf();
};
ATTR int O<H>::I<int>::sdm = 1;
ATTR int O<H>::I<int>::f() { return 2; }
ATTR O<H>::I<int>::I() = default;
ATTR int O<H>::I<int>::N::n = 3;
ATTR int O<H>::I<int>::N::g() { return 4; }
ATTR O<H>::I<int>::N::N() = default;
int O<H>::I<int>::N::n_in = 14;
int O<H>::I<int>::N::g_in() { return 15; }
ATTR int O<H>::I<int>::N::Deep::d = 5;
ATTR int O<H>::I<int>::N::Deep::h() { return 6; }
ATTR int O<H>::I<int>::OutN::on = 7;
ATTR int O<H>::I<int>::OutN::og() { return 8; }
int O<H>::I<int>::N::OutDeep::od = 9;
void O<H>::I<int>::N::OutDeep::vf() {}

template <class T> struct X {};
template <> struct X<H> {
  static int xs;
  int xf();
  struct XN { static int xn; int xg(); };
};
ATTR int X<H>::xs = 10;
ATTR int X<H>::xf() { return 11; }
ATTR int X<H>::XN::xn = 12;
ATTR int X<H>::XN::xg() { return 13; }
"#;

#[test]
fn class_scope_spec_hidden_arg_visibility() {
    // WP-4138 (3): visibility of out-of-line members of a class-scope explicit
    // specialization instantiated with a hidden template argument `H`.
    let all_syms = [
        "_ZN1OI1HE1IIiE3sdmE",
        "_ZN1OI1HE1IIiE1fEv",
        "_ZN1OI1HE1IIiEC2Ev",
        "_ZN1OI1HE1IIiE1N1nE",
        "_ZN1OI1HE1IIiE1N1gEv",
        "_ZN1OI1HE1IIiE1NC2Ev",
        "_ZN1OI1HE1IIiE1N4n_inE",
        "_ZN1OI1HE1IIiE1N4g_inEv",
        "_ZN1OI1HE1IIiE1N4Deep1dE",
        "_ZN1OI1HE1IIiE1N4Deep1hEv",
        "_ZN1OI1HE1IIiE4OutN2onE",
        "_ZN1OI1HE1IIiE4OutN2ogEv",
        "_ZN1OI1HE1IIiE1N7OutDeep2odE",
        "_ZN1OI1HE1IIiE1N7OutDeep2vfEv",
        "_ZTVN1OI1HE1IIiE1N7OutDeepE",
        "_ZN1XI1HE2xsE",
        "_ZN1XI1HE2xfEv",
        "_ZN1XI1HE2XN2xnE",
        "_ZN1XI1HE2XN2xgEv",
    ];
    let default_when_attr_default = [
        "_ZN1OI1HE1IIiE1N1nE",
        "_ZN1OI1HE1IIiE1N1gEv",
        "_ZN1OI1HE1IIiE1NC2Ev",
        "_ZN1OI1HE1IIiE1N4Deep1dE",
        "_ZN1OI1HE1IIiE1N4Deep1hEv",
        "_ZN1OI1HE1IIiE1N7OutDeep2odE",
        "_ZN1OI1HE1IIiE1N7OutDeep2vfEv",
        "_ZTVN1OI1HE1IIiE1N7OutDeepE",
        "_ZN1XI1HE2xsE",
        "_ZN1XI1HE2xfEv",
        "_ZN1XI1HE2XN2xnE",
        "_ZN1XI1HE2XN2xgEv",
    ];

    for arch in [Arch::X86_64, Arch::AArch64] {
        for compat in [19, 22] {
            for flag_vis in [kiln_llvm::Visibility::Default, kiln_llvm::Visibility::Hidden] {
                for (attr_kind, attr_str) in [
                    ("none", ""),
                    ("default", r#"__attribute__((visibility("default")))"#),
                    ("hidden", r#"__attribute__((visibility("hidden")))"#),
                ] {
                    let src = CLASS_SCOPE_HIDDEN_VIS_TPL.replace("ATTR", attr_str);
                    let ir = emit_cpp_ir_full(&src, Std::Cxx20, compat, arch, flag_vis);
                    for sym in all_syms {
                        let line = find_ir_line(&ir, sym).unwrap_or_else(|| {
                            panic!("missing {sym} ({attr_kind}, {flag_vis:?})\n{ir}")
                        });
                        let expect_default =
                            attr_kind == "default" && default_when_attr_default.contains(&sym);
                        let is_hidden = line.contains(" hidden ");
                        assert_eq!(
                            !is_hidden, expect_default,
                            "visibility mismatch for {sym} (attr={attr_kind} flag={flag_vis:?} arch={arch:?} compat={compat}): {line}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn named_module_class_scope_outn() {
    // WP-4138: named-module `OutN` defined out-of-line in the interface unit
    // emits strong `on`, `og`, `ov`, vtable, and RTTI while importers emit
    // external declarations.
    let iface = r"
export module m_outn;
export template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> { struct OutN; };
};
struct O<char>::I<int>::OutN {
  static int on;
  int og();
  virtual int ov();
};
int O<char>::I<int>::OutN::on = 7;
int O<char>::I<int>::OutN::og() { return 8; }
int O<char>::I<int>::OutN::ov() { return 9; }
";
    let imp = r"
import m_outn;
int use() {
  O<char>::I<int>::OutN x;
  O<char>::I<int>::OutN* p = &x;
  return O<char>::I<int>::OutN::on + x.og() + p->ov();
}
";
    let iface_ir = emit_module_ir(iface, "m_outn.cppm", &[]);
    let iface_syms = parse_ir_sym_kinds(&iface_ir);
    assert_eq!(
        iface_syms.get("_ZNW6m_outn1OIcE1IIiE4OutN2ogEv").copied(),
        Some(IrSymKind::ExternalDef)
    );
    assert_eq!(
        iface_syms.get("_ZNW6m_outn1OIcE1IIiE4OutN2ovEv").copied(),
        Some(IrSymKind::ExternalDef)
    );
    assert!(
        find_ir_line(&iface_ir, "_ZNW6m_outn1OIcE1IIiE4OutN2onE")
            .is_some_and(|l| l.contains("= dso_local global i32 7")),
        "expected strong OutN::on in module interface:\n{iface_ir}"
    );
    assert!(
        find_ir_line(&iface_ir, "_ZTVNW6m_outn1OIcE1IIiE4OutNE")
            .is_some_and(|l| l.contains("= dso_local unnamed_addr constant")),
        "expected strong OutN vtable in module interface:\n{iface_ir}"
    );

    let imp_ir = emit_module_ir(imp, "importer.cpp", &[("m_outn", iface)]);
    let imp_syms = parse_ir_sym_kinds(&imp_ir);
    assert_eq!(imp_syms.get("_ZNW6m_outn1OIcE1IIiE4OutN2ogEv").copied(), Some(IrSymKind::Decl));
    assert!(
        find_ir_line(&imp_ir, "_ZNW6m_outn1OIcE1IIiE4OutN2onE")
            .is_some_and(|l| l.contains("= external global i32")),
        "expected external OutN::on in importer:\n{imp_ir}"
    );
    assert!(
        find_ir_line(&imp_ir, "_ZTVNW6m_outn1OIcE1IIiE4OutNE")
            .is_some_and(|l| l.contains("= external unnamed_addr constant")),
        "expected external OutN vtable in importer:\n{imp_ir}"
    );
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

const CLASS_SCOPE_NESTED_STATIC_CXX17_PLUS_SRC: &str = r#"
template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    struct Nn {
      static constexpr int x_decl_only = 7;
      static constexpr int x_const_decl = 7;
      static const int y_const_decl = 8;
      static constexpr int x_def = 7;
      static constexpr int x_def_unused = 7;
      static constexpr int x_inline_def = 7;
      static constexpr int x_inline_def_unused = 7;
      static constexpr int x_const_def = 7;
      struct Nnn {
        static const int w_decl = 8;
      };
      template <class V> static constexpr int nvt = 1;
    };
    struct Ool;
    static const int dx = 7;
    static int dz;
    static constexpr int dc_after_use = 5;
    static constexpr int dc_redef = 5;
    template <class V> static constexpr int vt = 1;
    template <class V> static constexpr int vt_unused = 1;
    template <class V> static constexpr int ivt = 1;
    template <class V> static constexpr int ivt_unused = 1;
    template <class V> static constexpr int cvt = 1;
    template <class V> static constexpr int cwg_vt = 1;
    template <> static constexpr int cwg_vt<long> = 15;
    template <> static constexpr int cwg_vt<short> = 16;
    template <class V> static inline int cwg_inline_uninit = 1;
    template <> inline int cwg_inline_uninit<long>;
  };
};

// Bug 1: C++17+ out-of-line declaration of constexpr static member of Nn (no init).
constexpr int O<char>::I<int>::Nn::x_decl_only;
// Bug 2: out-of-line const declarations without initializer -> declaration only.
const int O<char>::I<int>::Nn::x_const_decl;
const int O<char>::I<int>::Nn::y_const_decl;
const int O<char>::I<int>::Nn::Nnn::w_decl;
// Out-of-line definitions of Nn static members.
constexpr int O<char>::I<int>::Nn::x_def = 9;
constexpr int O<char>::I<int>::Nn::x_def_unused = 10;
inline constexpr int O<char>::I<int>::Nn::x_inline_def = 11;
inline constexpr int O<char>::I<int>::Nn::x_inline_def_unused = 12;
const int O<char>::I<int>::Nn::x_const_def = 13;

// Control: member class of I<int> defined out-of-line -> ordinary redundant redecl.
struct O<char>::I<int>::Ool {
  static constexpr int x = 7;
};
constexpr int O<char>::I<int>::Ool::x;

// Control: direct members of I<int> remain strong definitions; in C++17+ a
// redundant out-of-line redecl after use keeps linkonce_odr while a redefining
// out-of-line constexpr definition gets weak_odr + comdat (WP-4174).
const int O<char>::I<int>::dx;
int O<char>::I<int>::dz;
static_assert(O<char>::I<int>::dc_after_use == 5, "");
constexpr int O<char>::I<int>::dc_after_use;
constexpr int O<char>::I<int>::dc_redef = 5;

// Control: non-template class static members.
struct PlainS {
  static constexpr int x = 7;
  static const int y = 8;
};
const int PlainS::x;
const int PlainS::y;

// Bug 3: explicit specializations of constexpr static member variable templates in I<int>.
template <> constexpr int O<char>::I<int>::vt<long> = 9;
template <> constexpr int O<char>::I<int>::vt_unused<long> = 10;
template <> inline constexpr int O<char>::I<int>::ivt<long> = 11;
template <> inline constexpr int O<char>::I<int>::ivt_unused<long> = 12;
template <> const int O<char>::I<int>::cvt<long> = 13;
template <> constexpr int O<char>::I<int>::Nn::nvt<long> = 14;

const int *use_ptrs() {
  static const int *ps[] = {
      &O<char>::I<int>::Nn::x_const_decl,
      &O<char>::I<int>::Nn::y_const_decl,
      &O<char>::I<int>::Nn::Nnn::w_decl,
      &O<char>::I<int>::Nn::x_def,
      &O<char>::I<int>::Nn::x_inline_def,
      &O<char>::I<int>::Nn::x_const_def,
      &O<char>::I<int>::Ool::x,
      &O<char>::I<int>::dx,
      &O<char>::I<int>::dc_after_use,
      &O<char>::I<int>::dc_redef,
      &PlainS::x,
      &PlainS::y,
      &O<char>::I<int>::vt<long>,
      &O<char>::I<int>::ivt<long>,
      &O<char>::I<int>::cvt<long>,
      &O<char>::I<int>::Nn::nvt<long>,
      &O<char>::I<int>::cwg_vt<long>,
  };
  return ps[0];
}
int *use_mut() {
  static int *ps[] = {&O<char>::I<int>::dz, &O<char>::I<int>::cwg_inline_uninit<long>};
  return ps[0];
}
"#;

const CLASS_SCOPE_NESTED_STATIC_CXX14_SRC: &str = r#"
template <class T> struct O {
  template <class U> struct I;
  template <> struct I<int> {
    struct Nn {
      static constexpr int x_const_decl = 7;
      static const int y_const_decl = 8;
      struct Nnn {
        static const int w_decl = 8;
      };
    };
    struct Ool;
    static const int dx = 7;
    static int dz;
    static constexpr int dc = 5;
    static constexpr int dc_const = 6;
    static constexpr int dc_after_use = 7;
    static constexpr int dc_unused = 8;
    template <class V> static constexpr int vt = 1;
  };
};
const int O<char>::I<int>::Nn::x_const_decl;
const int O<char>::I<int>::Nn::y_const_decl;
const int O<char>::I<int>::Nn::Nnn::w_decl;
struct O<char>::I<int>::Ool {
  static constexpr int x = 7;
};
constexpr int O<char>::I<int>::Ool::x;
const int O<char>::I<int>::dx;
int O<char>::I<int>::dz;
constexpr int O<char>::I<int>::dc;
const int O<char>::I<int>::dc_const;
static_assert(O<char>::I<int>::dc_after_use == 7, "");
constexpr int O<char>::I<int>::dc_after_use;
constexpr int O<char>::I<int>::dc_unused;
struct PlainS {
  static constexpr int x = 7;
  static const int y = 8;
};
const int PlainS::x;
const int PlainS::y;
template <> constexpr int O<char>::I<int>::vt<long> = 9;
const int *use_ptrs() {
  static const int *ps[] = {
      &O<char>::I<int>::Nn::x_const_decl,
      &O<char>::I<int>::Nn::y_const_decl,
      &O<char>::I<int>::Nn::Nnn::w_decl,
      &O<char>::I<int>::Ool::x,
      &O<char>::I<int>::dx,
      &O<char>::I<int>::dc,
      &O<char>::I<int>::dc_const,
      &O<char>::I<int>::dc_after_use,
      &PlainS::x,
      &PlainS::y,
      &O<char>::I<int>::vt<long>,
  };
  return ps[0];
}
int *use_mut() { return &O<char>::I<int>::dz; }
"#;

#[test]
fn class_scope_nested_member_static_and_var_template_spec_ir_linkage() {
    use kiln_llvm::Linkage as LlvmLinkage;

    let expect_def =
        |m: &kiln_llvm::Module, std: Std, sym: &str, linkage: LlvmLinkage, comdat: bool| {
            let g = m
                .get_global(sym)
                .unwrap_or_else(|| panic!("expected global {sym} to be emitted ({std:?})"));
            let gv = m.global(g);
            assert!(gv.initializer().is_some(), "expected {sym} to be a definition ({std:?})");
            assert_eq!(gv.linkage, linkage, "wrong linkage for {sym} ({std:?})");
            assert_eq!(gv.comdat.is_some(), comdat, "wrong comdat presence for {sym} ({std:?})");
        };
    let expect_decl = |m: &kiln_llvm::Module, std: Std, sym: &str| {
        let g = m
            .get_global(sym)
            .unwrap_or_else(|| panic!("expected declaration {sym} to be referenced ({std:?})"));
        let gv = m.global(g);
        assert!(
            gv.initializer().is_none(),
            "expected {sym} to be declaration-only, not a definition ({std:?})"
        );
        assert_eq!(gv.linkage, LlvmLinkage::External, "wrong decl linkage for {sym} ({std:?})");
        assert!(gv.comdat.is_none(), "declaration {sym} must have no comdat ({std:?})");
    };
    let expect_omitted = |m: &kiln_llvm::Module, std: Std, sym: &str| {
        assert!(m.get_global(sym).is_none(), "expected {sym} to be omitted ({std:?})");
    };

    for std in [Std::Cxx17, Std::Cxx20, Std::Cxx26] {
        let m = emit_module_for_std(CLASS_SCOPE_NESTED_STATIC_CXX17_PLUS_SRC, std);
        // Bug 1: unreferenced declaration-only constexpr static member of Nn.
        expect_omitted(&m, std, "_ZN1OIcE1IIiE2Nn11x_decl_onlyE");
        // Bug 2: const out-of-line declarations without initializer are declaration-only.
        expect_decl(&m, std, "_ZN1OIcE1IIiE2Nn12x_const_declE");
        expect_decl(&m, std, "_ZN1OIcE1IIiE2Nn12y_const_declE");
        expect_decl(&m, std, "_ZN1OIcE1IIiE2Nn3Nnn6w_declE");
        // Out-of-line definitions of Nn static members.
        expect_def(&m, std, "_ZN1OIcE1IIiE2Nn5x_defE", LlvmLinkage::WeakOdr, true);
        expect_def(&m, std, "_ZN1OIcE1IIiE2Nn12x_def_unusedE", LlvmLinkage::WeakOdr, true);
        expect_def(&m, std, "_ZN1OIcE1IIiE2Nn12x_inline_defE", LlvmLinkage::LinkOnceOdr, true);
        expect_omitted(&m, std, "_ZN1OIcE1IIiE2Nn19x_inline_def_unusedE");
        expect_def(&m, std, "_ZN1OIcE1IIiE2Nn11x_const_defE", LlvmLinkage::External, false);
        // Controls: out-of-line defined member class, direct I<int> members, non-template class.
        expect_def(&m, std, "_ZN1OIcE1IIiE3Ool1xE", LlvmLinkage::WeakOdr, true);
        expect_def(&m, std, "_ZN1OIcE1IIiE2dxE", LlvmLinkage::External, false);
        expect_def(&m, std, "_ZN1OIcE1IIiE2dzE", LlvmLinkage::External, false);
        expect_def(&m, std, "_ZN1OIcE1IIiE12dc_after_useE", LlvmLinkage::LinkOnceOdr, true);
        expect_def(&m, std, "_ZN1OIcE1IIiE8dc_redefE", LlvmLinkage::WeakOdr, true);
        expect_def(&m, std, "_ZN6PlainS1xE", LlvmLinkage::WeakOdr, true);
        expect_def(&m, std, "_ZN6PlainS1yE", LlvmLinkage::External, false);
        // Bug 3: constexpr static member variable template explicit specializations in I<int>.
        expect_def(&m, std, "_ZN1OIcE1IIiE2vtIlEE", LlvmLinkage::WeakOdr, true);
        expect_def(&m, std, "_ZN1OIcE1IIiE9vt_unusedIlEE", LlvmLinkage::WeakOdr, true);
        expect_def(&m, std, "_ZN1OIcE1IIiE3ivtIlEE", LlvmLinkage::LinkOnceOdr, true);
        expect_omitted(&m, std, "_ZN1OIcE1IIiE10ivt_unusedIlEE");
        expect_def(&m, std, "_ZN1OIcE1IIiE3cvtIlEE", LlvmLinkage::External, false);
        expect_def(&m, std, "_ZN1OIcE1IIiE2Nn3nvtIlEE", LlvmLinkage::WeakOdr, true);
        expect_def(&m, std, "_ZN1OIcE1IIiE6cwg_vtIlEE", LlvmLinkage::LinkOnceOdr, true);
        expect_omitted(&m, std, "_ZN1OIcE1IIiE6cwg_vtIsEE");
        expect_def(&m, std, "_ZN1OIcE1IIiE17cwg_inline_uninitIlEE", LlvmLinkage::LinkOnceOdr, true);
    }

    // C++14: declaration-only Nn::x stays external decl; direct constexpr I<int> members
    // and Ool/PlainS/vt stay strong External (WP-4159, WP-4174).
    let m14 = emit_module_for_std(CLASS_SCOPE_NESTED_STATIC_CXX14_SRC, Std::Cxx14);
    expect_decl(&m14, Std::Cxx14, "_ZN1OIcE1IIiE2Nn12x_const_declE");
    expect_decl(&m14, Std::Cxx14, "_ZN1OIcE1IIiE2Nn12y_const_declE");
    expect_decl(&m14, Std::Cxx14, "_ZN1OIcE1IIiE2Nn3Nnn6w_declE");
    expect_def(&m14, Std::Cxx14, "_ZN1OIcE1IIiE3Ool1xE", LlvmLinkage::External, false);
    expect_def(&m14, Std::Cxx14, "_ZN1OIcE1IIiE2dxE", LlvmLinkage::External, false);
    expect_def(&m14, Std::Cxx14, "_ZN1OIcE1IIiE2dzE", LlvmLinkage::External, false);
    expect_def(&m14, Std::Cxx14, "_ZN1OIcE1IIiE2dcE", LlvmLinkage::External, false);
    expect_def(&m14, Std::Cxx14, "_ZN1OIcE1IIiE8dc_constE", LlvmLinkage::External, false);
    expect_def(&m14, Std::Cxx14, "_ZN1OIcE1IIiE12dc_after_useE", LlvmLinkage::External, false);
    expect_def(&m14, Std::Cxx14, "_ZN1OIcE1IIiE9dc_unusedE", LlvmLinkage::External, false);
    expect_def(&m14, Std::Cxx14, "_ZN6PlainS1xE", LlvmLinkage::External, false);
    expect_def(&m14, Std::Cxx14, "_ZN6PlainS1yE", LlvmLinkage::External, false);
    expect_def(&m14, Std::Cxx14, "_ZN1OIcE1IIiE2vtIlEE", LlvmLinkage::External, false);
}

const EXTERN_TEMPLATE_CONSTEXPR_TLS_EXT_SRC: &str = r"
struct S { int x; int y; };
struct M { mutable int m; };
struct D { int x; constexpr D(int v) : x(v) {} ~D(); };
struct Empty {};
union U { int i; double d; };
struct TlsDtor { int x; ~TlsDtor(); };
int dyn();
extern int g;

template <class T> struct A {
  static constexpr int v = 1;
  static constexpr S s = {2, 3};
  static constexpr Empty e{};
  static constexpr U u = {1};
  static inline constexpr int iv = 4;
  static inline const int ici = 5;
  static const int ci = 6;
  static const int ci_ool_init;
  static const int ci_ool_noinit = 7;
  static constexpr int ce_ool = 8;
  static constexpr M cem = {9};
  static inline const D cd = D(10);
  static inline const int dc = dyn();
  static inline int mut = 11;
  static inline int &r = g;
  static inline const int &r_tmp = 5;
  __attribute__((weak)) static constexpr int w = 12;

  static inline thread_local int t = 0;
  static inline thread_local int t_noinit;
  static inline thread_local int t_dyn = dyn();
  static inline thread_local TlsDtor t_dtor = {1};
  static inline thread_local constinit int t_ci = 5;
  static constexpr thread_local int t_ce = 6;
  static inline thread_local const int t_cint = 7;
  static inline thread_local const S t_cs = {8, 9};
  static thread_local int t_noninline;
  static thread_local int t_noninline_dyn;
};

template <class T> const int A<T>::ci_ool_init = 13;
template <class T> const int A<T>::ci_ool_noinit;
template <class T> constexpr int A<T>::ce_ool;
template <class T> thread_local int A<T>::t_noninline = 14;
template <class T> thread_local int A<T>::t_noninline_dyn = dyn();

template <class T> constexpr int vce = 21;
template <class T> const int vc = 22;
template <class T> int vm = 23;
template <class T> thread_local int vt = 24;
template <class T> thread_local const int vtc = 25;
template <class T> thread_local constinit int vt_ci = 26;
template <class T> thread_local constexpr int vt_ce = 27;

extern template struct A<int>;
extern template constexpr int vce<int>;
extern template const int vc<int>;
extern template int vm<int>;
extern template thread_local int vt<int>;
extern template thread_local const int vtc<int>;
extern template thread_local constinit int vt_ci<int>;
extern template thread_local constexpr int vt_ce<int>;

int use_all() {
  const void *ps[] = {
      &A<int>::v, &A<int>::s, &A<int>::e, &A<int>::u, &A<int>::iv, &A<int>::ici,
      &A<int>::ci, &A<int>::ci_ool_init, &A<int>::ci_ool_noinit, &A<int>::ce_ool,
      &A<int>::cem, &A<int>::cd, &A<int>::dc, &A<int>::mut, &A<int>::r, &A<int>::r_tmp,
      &A<int>::w, &A<int>::t_ce, &A<int>::t_cint, &A<int>::t_cs,
      &vce<int>, &vc<int>, &vm<int>, &vtc<int>, &vt_ce<int>,
  };
  return (ps[0] != nullptr)
      + *&A<int>::v + A<int>::t + A<int>::t_noinit + A<int>::t_dyn
      + A<int>::t_dtor.x + A<int>::t_ci + A<int>::t_noninline + A<int>::t_noninline_dyn
      + vt<int> + vt_ci<int>;
}
";

const EXTERN_TEMPLATE_CONSTEXPR_TLS_DEF_SRC: &str = r"
struct TlsDtor { int x; ~TlsDtor(); };
int dyn();
template <class T> struct A {
  static constexpr int v = 1;
  static inline thread_local int t = 0;
  static inline thread_local int t_dyn = dyn();
  static inline thread_local TlsDtor t_dtor = {1};
  static inline thread_local constinit int t_ci = 5;
  static constexpr thread_local int t_ce = 6;
};
template struct A<int>;
";

const EXTERN_TEMPLATE_CONSTEXPR_CXX14_SRC: &str = r"
template <class T> struct A {
  static constexpr int v = 1;
  static constexpr int v_ool = 2;
  static const int ci = 3;
  static const int ci_ool_init;
  static const int ci_ool_noinit = 4;
};
template <class T> constexpr int A<T>::v_ool;
template <class T> const int A<T>::ci_ool_init = 5;
template <class T> const int A<T>::ci_ool_noinit;
extern template struct A<int>;
const void *use_all() {
  const void *ps[] = {
      &A<int>::v, &A<int>::v_ool, &A<int>::ci, &A<int>::ci_ool_init, &A<int>::ci_ool_noinit,
  };
  return ps[0];
}
";

fn expect_avail_ext(m: &kiln_llvm::Module, std: Std, sym: &str, constant: bool) {
    let g = m
        .get_global(sym)
        .unwrap_or_else(|| panic!("expected global {sym} to be emitted ({std:?})"));
    let gv = m.global(g);
    assert!(gv.initializer().is_some(), "expected {sym} to carry initializer ({std:?})");
    assert_eq!(
        gv.linkage,
        kiln_llvm::Linkage::AvailableExternally,
        "expected available_externally for {sym} ({std:?})"
    );
    assert_eq!(gv.is_constant, constant, "wrong constant flag for {sym} ({std:?})");
    assert!(gv.comdat.is_none(), "available_externally {sym} must have no comdat ({std:?})");
    assert!(!gv.dso_local, "available_externally {sym} must not be dso_local ({std:?})");
}

fn expect_ext_decl(m: &kiln_llvm::Module, std: Std, sym: &str, linkage: kiln_llvm::Linkage) {
    let g = m
        .get_global(sym)
        .unwrap_or_else(|| panic!("expected declaration {sym} to be emitted ({std:?})"));
    let gv = m.global(g);
    assert!(gv.initializer().is_none(), "expected {sym} to be declaration-only ({std:?})");
    assert_eq!(gv.linkage, linkage, "wrong decl linkage for {sym} ({std:?})");
    assert!(gv.comdat.is_none(), "declaration {sym} must have no comdat ({std:?})");
}

fn expect_ext_tls_wrapper(m: &kiln_llvm::Module, std: Std, suffix: &str) {
    let ztw = format!("_ZTW{suffix}");
    let zth = format!("_ZTH{suffix}");
    let f = m.get_function(&ztw).unwrap_or_else(|| panic!("expected TLS wrapper {ztw} ({std:?})"));
    let fv = m.func(f);
    assert!(!fv.is_declaration(), "expected {ztw} to be defined ({std:?})");
    assert_eq!(
        fv.linkage,
        kiln_llvm::Linkage::LinkOnceOdr,
        "extern-template TLS wrapper {ztw} must be linkonce_odr ({std:?})"
    );
    assert_eq!(fv.visibility, kiln_llvm::Visibility::Hidden, "{ztw} must be hidden ({std:?})");
    assert!(fv.comdat.is_some(), "{ztw} must have a comdat ({std:?})");
    let h = m
        .get_function(&zth)
        .unwrap_or_else(|| panic!("expected extern_weak init decl {zth} ({std:?})"));
    let hv = m.func(h);
    assert!(hv.is_declaration(), "expected {zth} to be declaration-only ({std:?})");
    assert_eq!(
        hv.linkage,
        kiln_llvm::Linkage::ExternWeak,
        "expected {zth} to be extern_weak ({std:?})"
    );
}

#[test]
fn extern_template_static_constexpr_and_thread_local_ir_linkage() {
    use kiln_llvm::Linkage as LlvmLinkage;

    for std in [Std::Cxx20, Std::Cxx26] {
        let m = emit_module_for_std(EXTERN_TEMPLATE_CONSTEXPR_TLS_EXT_SRC, std);
        // Constant-initialized static members & var templates under extern template:
        // available_externally constant (including aggregate, union, ref, constexpr TLS).
        for sym in [
            "_ZN1AIiE1vE",
            "_ZN1AIiE1sE",
            "_ZN1AIiE1eE",
            "_ZN1AIiE1uE",
            "_ZN1AIiE2ivE",
            "_ZN1AIiE3iciE",
            "_ZN1AIiE2ciE",
            "_ZN1AIiE11ci_ool_initE",
            "_ZN1AIiE6ce_oolE",
            "_ZN1AIiE1rE",
            "_ZN1AIiE5r_tmpE",
            "_ZN1AIiE4t_ceE",
            "_ZN1AIiE6t_cintE",
            "_Z3vceIiE",
            "_Z2vcIiE",
            "_Z3vtcIiE",
            "_Z5vt_ceIiE",
        ] {
            expect_avail_ext(&m, std, sym, true);
        }
        // Lifetime-extended temporary for `static inline const int &r_tmp = 5;`.
        expect_avail_ext(&m, std, "_ZGRN1AIiE5r_tmpE_", false);

        // Non-constant / mutable / destructed / dynamic / initializer-less out-of-line:
        // stay external declarations without initializers.
        for sym in [
            "_ZN1AIiE13ci_ool_noinitE",
            "_ZN1AIiE3cemE",
            "_ZN1AIiE2cdE",
            "_ZN1AIiE2dcE",
            "_ZN1AIiE3mutE",
            "_ZN1AIiE1tE",
            "_ZN1AIiE8t_noinitE",
            "_ZN1AIiE5t_dynE",
            "_ZN1AIiE6t_dtorE",
            "_ZN1AIiE4t_ciE",
            "_ZN1AIiE4t_csE",
            "_ZN1AIiE11t_noninlineE",
            "_ZN1AIiE15t_noninline_dynE",
            "_Z2vmIiE",
            "_Z2vtIiE",
            "_Z5vt_ciIiE",
        ] {
            expect_ext_decl(&m, std, sym, LlvmLinkage::External);
        }
        expect_ext_decl(&m, std, "_ZN1AIiE1wE", LlvmLinkage::ExternWeak);

        // Non-constinit/non-constexpr thread_local members & var templates read via
        // linkonce_odr hidden _ZTW wrapper calling extern_weak _ZTH.
        for suffix in [
            "N1AIiE1tE",
            "N1AIiE8t_noinitE",
            "N1AIiE5t_dynE",
            "N1AIiE6t_dtorE",
            "N1AIiE4t_csE",
            "N1AIiE11t_noninlineE",
            "N1AIiE15t_noninline_dynE",
            "2vtIiE",
        ] {
            expect_ext_tls_wrapper(&m, std, suffix);
        }
        // constinit, constexpr, and constant-initialized integral const TLS skip _ZTW.
        for suffix in
            ["N1AIiE4t_ciE", "N1AIiE4t_ceE", "N1AIiE6t_cintE", "5vt_ciIiE", "5vt_ceIiE", "3vtcIiE"]
        {
            let ztw = format!("_ZTW{suffix}");
            assert!(m.get_function(&ztw).is_none(), "did not expect TLS wrapper {ztw} ({std:?})");
        }
    }
}

#[test]
fn extern_template_def_and_cxx14_ir_linkage() {
    use kiln_llvm::{Linkage as LlvmLinkage, Visibility};

    // Explicit instantiation definition TU emits weak_odr definitions, weak_odr hidden
    // _ZTW wrappers, and weak_odr _ZTH aliases for dynamic/destructed TLS members.
    let m_def = emit_module_for_std(EXTERN_TEMPLATE_CONSTEXPR_TLS_DEF_SRC, Std::Cxx20);
    for sym in ["_ZN1AIiE1vE", "_ZN1AIiE1tE", "_ZN1AIiE5t_dynE", "_ZN1AIiE6t_dtorE"] {
        let g = m_def.get_global(sym).unwrap_or_else(|| panic!("expected def {sym}"));
        let gv = m_def.global(g);
        assert!(gv.initializer().is_some());
        assert_eq!(gv.linkage, LlvmLinkage::WeakOdr);
        assert!(gv.comdat.is_some());
    }
    for suffix in ["N1AIiE1tE", "N1AIiE5t_dynE", "N1AIiE6t_dtorE", "N1AIiE4t_ciE", "N1AIiE4t_ceE"] {
        let ztw = format!("_ZTW{suffix}");
        let f = m_def.get_function(&ztw).unwrap_or_else(|| panic!("expected def {ztw}"));
        assert_eq!(m_def.func(f).linkage, LlvmLinkage::WeakOdr);
        assert_eq!(m_def.func(f).visibility, Visibility::Hidden);
        assert!(m_def.func(f).comdat.is_some());
    }
    let def_ir = m_def.to_string();
    assert!(def_ir.contains("@_ZTHN1AIiE5t_dynE = weak_odr dso_local alias void ()"));
    assert!(def_ir.contains("@_ZTHN1AIiE6t_dtorE = weak_odr dso_local alias void ()"));
    assert!(!def_ir.contains("@_ZTHN1AIiE1tE"));

    // C++14: non-inline static constexpr without out-of-line def (or with initialized
    // out-of-line def) is available_externally; initializer-less out-of-line def stays external.
    let m14 = emit_module_for_std(EXTERN_TEMPLATE_CONSTEXPR_CXX14_SRC, Std::Cxx14);
    for sym in ["_ZN1AIiE1vE", "_ZN1AIiE2ciE", "_ZN1AIiE11ci_ool_initE"] {
        let g = m14.get_global(sym).unwrap_or_else(|| panic!("expected global {sym}"));
        let gv = m14.global(g);
        assert!(gv.initializer().is_some());
        assert_eq!(gv.linkage, LlvmLinkage::AvailableExternally);
        assert!(gv.is_constant);
        assert!(gv.comdat.is_none());
        assert!(!gv.dso_local);
    }
    for sym in ["_ZN1AIiE5v_oolE", "_ZN1AIiE13ci_ool_noinitE"] {
        let g = m14.get_global(sym).unwrap_or_else(|| panic!("expected decl {sym}"));
        let gv = m14.global(g);
        assert!(gv.initializer().is_none());
        assert_eq!(gv.linkage, LlvmLinkage::External);
        assert!(gv.comdat.is_none());
    }
}

/// WP-4286: a 30-level `reflect_constant_array` constant DAG (`a_k = {p_{k-1}, p_{k-1}}`)
/// must complete quickly (linear, not `2^30`) across `Ast::linkage`, `Ast::is_tu_local`,
/// `kiln_abi::mangle` (`is_internal_symbol`, `mangle_decl`), and `kiln_codegen::emit`.
#[test]
fn shared_const_dag_30_levels_linkage_mangle_and_codegen() {
    use std::fmt::Write as _;

    let build_src = |leaf_decl: &str| {
        let mut src = String::from(
            "namespace std::meta {\n\
               using info = decltype(^^int);\n\
               template <class T> consteval T extract(info r);\n\
               template <class R> consteval info __kiln_reflect_constant_array(R&& r);\n\
             }\n\
             template <auto V> struct A;\n",
        );
        src.push_str(leaf_decl);
        for i in 1..=30 {
            let prev = i - 1;
            let _ = writeln!(
                src,
                "constexpr const void* a{i}[] = {{p{prev}, p{prev}}};\n\
                 constexpr const void* const* p{i} = std::meta::extract<const void* const*>(\
                 std::meta::__kiln_reflect_constant_array(a{i}));"
            );
        }
        src.push_str(
            "A<p30>* x;\n\
             void use_a(A<p30>* p) { x = p; }\n\
             const void* read_top() { return p30[0]; }\n",
        );
        src
    };

    let run_case = |src: &str, expect_link: Linkage, expect_tu_local: Option<bool>| {
        let sm = SourceManager::new();
        let file = sm.add_virtual("dag30.cpp", src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let target = Target::for_arch(Arch::X86_64);
        let opts = ParseOptions { std: Std::Cxx26, reflection: true, ..ParseOptions::default() };
        let mut tu = parse_tu(
            &sm,
            &interner,
            file,
            &engine,
            target.clone(),
            &opts,
            ConstexprLimits::default(),
        );
        let errors: Vec<String> = sink
            .take()
            .into_iter()
            .filter(|d| d.level >= Level::Error)
            .map(|d| d.message)
            .collect();
        assert!(errors.is_empty(), "parse errors: {errors:?}");

        let mut anon = AnonIds::new();
        let mut found_x = None;
        let mut found_a_spec = None;
        for d in tu.ast.decls.ids() {
            let link = tu.ast.linkage(d);
            let tu_local = tu.ast.is_tu_local(d);
            let _ = is_internal_symbol(&tu.ast, d);
            let node = tu.ast.decls.get(d);
            let name = tu.ast.names.simple_spelling(node.name(), tu.ast.symbols());
            if node.kind() == DeclKind::Var && name.as_deref() == Some("x") {
                found_x = Some((link, tu_local));
            }
            if matches!(node.kind(), DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization)
                && tu.ast.spec_info(d).is_some()
                && name.as_deref() == Some("A")
            {
                found_a_spec = Some((link, tu_local));
            }
            if matches!(
                node.kind(),
                DeclKind::Function | DeclKind::Var | DeclKind::VarTemplateSpecialization
            ) {
                let _ = mangle_decl(&tu.ast, &mut anon, d);
            }
        }
        assert_eq!(found_a_spec, Some((expect_link, expect_tu_local)), "A<p30> linkage/tu_local");
        assert_eq!(found_x, Some((expect_link, Some(false))), "x linkage/tu_local");

        let cg_opts =
            CodegenOptions { source_filename: "dag30.cpp".to_owned(), ..CodegenOptions::default() };
        let m = emit(&mut tu.ast, &mut tu.oven, &target, &cg_opts).expect("codegen");
        let ir = m.to_string();
        assert!(ir.contains("read_top"), "expected read_top in IR");
    };

    // Case 1: external leaf (`constexpr int a0[] = {1, 0};`).
    let ext_src = build_src(
        "constexpr int a0[] = {1, 0};\n\
         constexpr const int* p0 = std::meta::extract<const int*>(\
         std::meta::__kiln_reflect_constant_array(a0));\n",
    );
    run_case(&ext_src, Linkage::External, Some(false));

    // Case 2: internal leaf (`static int s = 1;`).
    let int_src = build_src(
        "static int s = 1;\n\
         constexpr const int* a0[] = {&s, &s};\n\
         constexpr const int* const* p0 = std::meta::extract<const int* const*>(\
         std::meta::__kiln_reflect_constant_array(a0));\n",
    );
    run_case(&int_src, Linkage::Internal, Some(true));
}

fn gen_nested_local_classes(header: &str, k: usize, typedef_anon: bool, footer: &str) -> String {
    use std::fmt::Write as _;
    let mut s = format!("{header}\n");
    for i in 1..=k {
        if typedef_anon {
            let _ = writeln!(s, "  typedef struct {{ static int f() {{");
        } else {
            let _ = writeln!(s, "  struct C{i} {{ static int f() {{");
        }
    }
    s.push_str("    return 42;\n");
    for i in (1..=k).rev() {
        if typedef_anon {
            let _ = writeln!(s, "  }} }} L{i}; return L{i}::f();");
        } else {
            let _ = writeln!(s, "  }} }}; return C{i}::f();");
        }
    }
    s.push_str("}\n");
    s.push_str(footer);
    s
}

fn gen_nested_local_pair_dag(k: usize) -> String {
    use std::fmt::Write as _;
    let mut s = String::from(
        "template<class A, class B> struct Pair { static int v() { return sizeof(A) + sizeof(B); } };\n\
         inline int top() {\n\
           struct C1 { static int f(int) {\n",
    );
    for i in 2..=k {
        let _ = writeln!(
            s,
            "    struct C{i} {{ static int f(Pair<C{p}, C{p}>*) {{ static int s = Pair<C{p}, C{i}>::v();",
            p = i - 1
        );
    }
    s.push_str("      return s;\n");
    for i in (2..=k).rev() {
        let _ = writeln!(s, "    }} }}; return C{i}::f(nullptr);");
    }
    s.push_str("  } }; return C1::f(0);\n}\nint call_top() { return top(); }\n");
    s
}

fn assert_wp4244_case(name: &str, deep: &str, shallow: &str, expected: kiln_llvm::Linkage) {
    check_ir_agreement(deep, false);
    let m = emit_module_for_std(deep, Std::Cxx23);
    let nested_fns: Vec<_> = m
        .functions()
        .map(|(_, f)| f)
        .filter(|f| f.name().starts_with("_ZZ") && f.name().contains("1fE"))
        .collect();
    assert!(
        nested_fns.len() >= 32,
        "{name}: expected at least 32 nested local class methods, got {}",
        nested_fns.len()
    );
    for f in nested_fns {
        assert_eq!(
            f.linkage,
            expected,
            "{name}: nested local method {} has linkage {:?}, expected {expected:?}",
            f.name(),
            f.linkage
        );
    }
    check_ir_vs_clang(shallow);
}

/// WP-4244: nested local classes (`C1::f -> C2::f -> ... -> Ck::f`) used to
/// blow up exponentially (`O(2^k)`) in `kiln_abi::mangle::has_internal_linkage`
/// because each class walked both `!tag_externally_visible(ctx)` and the
/// enclosing context loop, and `is_internal_symbol` / `tag` did not share a
/// memo across recursive queries. Verify both deep nesting (`k = 32`) and
/// exact IR linkage parity with clang at shallow depth (`k = 4`).
#[test]
fn wp4244_nested_local_class_linkage_scaling_and_clang_parity() {
    use kiln_llvm::Linkage as LlvmLinkage;

    let cases = [
        (
            "inline_named",
            gen_nested_local_classes(
                "inline int top() {",
                32,
                false,
                "int use() { return top(); }\n",
            ),
            gen_nested_local_classes(
                "inline int top() {",
                4,
                false,
                "int use() { return top(); }\n",
            ),
            LlvmLinkage::LinkOnceOdr,
        ),
        (
            "noninline_named",
            gen_nested_local_classes("int top() {", 32, false, ""),
            gen_nested_local_classes("int top() {", 4, false, ""),
            LlvmLinkage::Internal,
        ),
        (
            "static_inline_named",
            gen_nested_local_classes(
                "static inline int top() {",
                32,
                false,
                "int use() { return top(); }\n",
            ),
            gen_nested_local_classes(
                "static inline int top() {",
                4,
                false,
                "int use() { return top(); }\n",
            ),
            LlvmLinkage::Internal,
        ),
        (
            "inline_typedef_anon",
            gen_nested_local_classes(
                "inline int top() {",
                32,
                true,
                "int use() { return top(); }\n",
            ),
            gen_nested_local_classes(
                "inline int top() {",
                4,
                true,
                "int use() { return top(); }\n",
            ),
            LlvmLinkage::LinkOnceOdr,
        ),
        (
            "template_fn_named",
            gen_nested_local_classes(
                "template<class T> int top() {",
                32,
                false,
                "int use() { return top<int>(); }\n",
            ),
            gen_nested_local_classes(
                "template<class T> int top() {",
                4,
                false,
                "int use() { return top<int>(); }\n",
            ),
            LlvmLinkage::LinkOnceOdr,
        ),
        (
            "outer_pair_dag",
            gen_nested_local_pair_dag(32),
            gen_nested_local_pair_dag(4),
            LlvmLinkage::LinkOnceOdr,
        ),
    ];

    for (name, deep, shallow, expected) in cases {
        assert_wp4244_case(name, &deep, &shallow, expected);
    }
}
