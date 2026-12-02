// [expr.prim.lambda.closure], Itanium mangling (WP-3956): inside `decltype(...)`
// and `noexcept(...)`, clang clears `LambdaContextDecl`, so a lambda in a
// variable initializer, NSDMI, or default argument does not inherit that
// declaration as its mangling context (falling back to the enclosing
// DeclContext, numbered only in a template instantiation / dependent context
// or an inline/templated function). Contrasted with direct lambdas, `sizeof`,
// and function-template signature `decltype` lambdas (which keep their
// signature mangling context).
template <class T> auto ne_tu = noexcept([] { return 23; }());
template <class T> auto dv = decltype([] { return 7; }){};
int use_dv() { return ne_tu<int> + dv<int>(); }

inline auto di = decltype([] { return 8; }){};
int use_di() { return di(); }

template <class T> struct S {
  static inline auto ds = decltype([] { return 9; }){};
  static inline auto ds2 = decltype([] { return 10; }){};
};
int use_ds() { return S<int>::ds() + S<int>::ds2(); }

struct NonTplS {
  static inline auto ds = decltype([] { return 11; }){};
  static inline auto ds_direct = [] { return 12; };
};
int use_nontpl_s() { return NonTplS::ds() + NonTplS::ds_direct(); }

namespace ns {
template <class T> auto ne_ns = noexcept([] { return 26; }());
template <class T> auto ndv = decltype([] { return 13; }){};
inline auto ndi = decltype([] { return 14; }){};
template <class T> using A = decltype([] { return 3; });
template <class T> constexpr decltype([] { return 1; }) vt{};
template <class T> decltype([] { return 2; }) *vtp = nullptr;
template <class T> auto d_after_vt = decltype([] { return 27; }){};
} // namespace ns
int use_ns() { return ns::ne_ns<int> + ns::ndv<int>() + ns::ndi(); }
int use_alias_noninline() { return ns::A<int>{}(); }
inline int use_alias_inline() { return ns::A<int>{}(); }
int call_alias_inline() { return use_alias_inline(); }
int use_vt_decltype() { return ns::vt<int>() + (*ns::vtp<int>)(); }
int use_vt_decltype_after() { return ns::vt<int>() + ns::d_after_vt<int>(); }
inline int use_vt_decltype_inline() { return ns::vt<double>() + (*ns::vtp<double>)(); }
int call_vt_decltype_inline() { return use_vt_decltype_inline(); }

template <class T> struct Box {
  int n = 0;
};
template <class T> constexpr decltype([] { return 28; }) xgvt{};
template <class T> constexpr Box<decltype([] {})> cbox{};
template <class T> constexpr int cpv = 0;
template <class T> constexpr decltype([] { return 29; }) cpv<T *>{};
int use_filescope_decltype_vt() { return xgvt<int>() + cbox<int>.n + cpv<int *>(); }
int use_filescope_decltype_vt_after() { return xgvt<int>() + cpv<int *>(); }

auto dn = decltype([] { return 15; }){};
int use_dn() { return dn(); }

inline int use_sl() {
  static auto sl = decltype([] { return 16; }){};
  return sl();
}
int call_sl() { return use_sl(); }

template <class T> auto dv_direct = [] { return 17; };
inline auto di_direct = [] { return 18; };
int use_direct() { return dv_direct<int>() + di_direct(); }

inline auto v_sz = (sizeof([] { return 1; }), [] { return 2; });
inline auto v_noex = (noexcept([] { return 1; }()), [] { return 2; });
inline auto v_dt = (decltype([] { return 1; }){}, [] { return 2; });
int use_seq() { return v_sz() + v_noex() + v_dt(); }

struct Nsdmi {
  int x = decltype([] { return 19; }){}();
};
int use_nsdmi() {
  Nsdmi n;
  return n.x;
}

template <class T> struct TNsdmi {
  int x = decltype([] { return 20; }){}();
};
int use_tnsdmi() {
  TNsdmi<int> n;
  return n.x;
}

struct DefArg {
  int f(int x = decltype([] { return 21; }){}()) { return x; }
};
int use_defarg() {
  DefArg d;
  return d.f();
}

// Regression checks: function-template signature and default template arg
// lambdas inside `decltype(...)` keep their exact mangling and linkage.
template <class T> auto ft_ret(T) -> decltype([] { return 22; }()) { return 22; }
template <class T> auto ft_ret_closure(T) -> decltype([] { return 23; }) { return {}; }
template <class T> int ft_param(T, decltype([] { return 24; }) l) { return l(); }
template <class T, class L = decltype([] { return 25; })> struct CDef {
  static int call() {
    L l;
    return l();
  }
};
int use_sig() { return ft_ret(0) + ft_ret_closure(0)() + ft_param(0, {}) + CDef<int>::call(); }
