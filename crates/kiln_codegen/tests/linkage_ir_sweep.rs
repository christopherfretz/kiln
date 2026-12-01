//! Sweep comparing `Ast::linkage` against `kiln_abi::mangle::is_internal_symbol`
//! and the emitted LLVM IR linkage for every symbol (WP-3899).
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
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
            // methods) may have `Linkage::None`; namespace-scope/specialization
            // symbols must never collapse to `Linkage::None`.
            let allowed_none = ast.semantic_parent(d).is_some_and(|p| {
                let pk = ast.decls.get(p).kind();
                pk.is_function() || ast.closure_lambda(p).is_some()
            });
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

fn extract_sym(s: &str) -> String {
    if let Some(quoted) = s.strip_prefix('"') {
        quoted.chars().take_while(|&c| c != '"').collect()
    } else {
        s.chars()
            .take_while(|&c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$'))
            .collect()
    }
}

const SWEEP_SRC: &str = r#"
namespace std {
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
namespace {
  struct X { int v = 1; };
  using AA = int;
  namespace Hidden {}
  namespace anon_al = N;
  template <class T> struct TT {};
  auto anon_lam = []() { return 1; };
  int anon_var = 5;
}
namespace al_hidden = Hidden;
static int static_obj = 7;
struct Ext { int v = 2; };
template <class T> struct ExtTT {};
int ext_obj = 8;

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
template <std::meta::info I> int ri() { return 1; }

void ext_fn() {
  static int stv = 1;
  struct LocC {};
  auto bloc = []() { return 2; };
  (void)stv; (void)g(LocC{}); (void)g(bloc);
}
inline void inl_fn() {
  static int istv = 1;
  struct InlLocC {};
  auto ibloc = []() { return 2; };
  (void)istv; (void)g(InlLocC{}); (void)g(ibloc);
}
static void int_fn() {
  static int sstv = 1;
  struct IntLocC {};
  (void)sstv; (void)g(IntLocC{});
}

int entry() {
  ext_fn();
  inl_fn();
  int_fn();
  constexpr auto dms_int = std::meta::data_member_spec(^^int, {.name = "a"});
  constexpr auto dms_x = std::meta::data_member_spec(^^X, {.name = "b"});
  return ext_x_obj.v + extern_c_x_obj.v + rx(1).v + deduced_x().v
       + el() + sl() + inl_el() + ext_anon_obj.k
       + f(X{}) + f(Ext{}) + g(X{}) + g(Ext{}) + g(anon_lam)
       + vt<X> + vt<Ext> + tt_f<TT>() + tt_f<ExtTT>()
       + nttp_ptr<&static_obj>() + nttp_ptr<&anon_var>() + nttp_ptr<&ext_obj>()
       + class_nttp_f<Holder{&static_obj}>() + class_nttp_f<Holder{&ext_obj}>()
       + ri<^^::>() + ri<^^al>() + ri<^^anon_al>() + ri<^^al_hidden>()
       + ri<^^AA>() + ri<^^EA>() + ri<dms_int>() + ri<dms_x>();
}
"#;

#[test]
fn linkage_agrees_with_ir_sweep() {
    check_ir_agreement(SWEEP_SRC, true);
}

#[test]
fn tu_local_specialization_conformance_ir_sweep() {
    let src = include_str!(
        "../../../tests/conformance/basic.link/tu-local-specialization-linkage-ir.cpp"
    );
    check_ir_agreement(src, false);
}
