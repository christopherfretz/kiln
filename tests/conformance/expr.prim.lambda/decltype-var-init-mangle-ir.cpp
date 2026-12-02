// [expr.prim.lambda.closure], Itanium mangling (WP-3956): lambdas inside
// `decltype(...)` / `noexcept(...)` in variable initializers clear
// `LambdaContextDecl` (`dv<int>` -> `_ZNKUlvE_clEv` internal, `di` ->
// `"_ZNK3$_0clEv"` internal, `S<int>::ds` -> `_ZNK1SIiEUlvE_clEv` linkonce_odr,
// `ns::ndv<int>` -> `_ZNK2nsUlvE_clEv` linkonce_odr), while direct lambdas and
// function-template signature `decltype` lambdas keep their mangling contexts.
//@ expect: ir
template <class T> auto ne_tu = noexcept([] { return 23; }());
template <class T> auto dv = decltype([] { return 7; }){};
int use_dv() { return ne_tu<int> + dv<int>(); }

inline auto di = decltype([] { return 8; }){};
int use_di() { return di(); }

template <class T> struct S {
  static inline auto ds = decltype([] { return 9; }){};
};
int use_ds() { return S<int>::ds(); }

namespace ns {
template <class T> auto ndv = decltype([] { return 10; }){};
inline auto ndi = decltype([] { return 11; }){};
template <class T> using A = decltype([] { return 3; });
template <class T> constexpr decltype([] { return 1; }) vt{};
template <class T> auto d_after_vt = decltype([] { return 17; }){};
} // namespace ns
int use_ns() { return ns::ndv<int>() + ns::ndi(); }
int use_alias_noninline() { return ns::A<int>{}(); }
inline int use_alias_inline() { return ns::A<int>{}(); }
int call_alias_inline() { return use_alias_inline(); }
int use_vt_decltype() { return ns::vt<int>(); }
int use_vt_decltype_after() { return ns::vt<int>() + ns::d_after_vt<int>(); }

template <class T> struct Box {
  int n = 0;
};
template <class T> constexpr decltype([] { return 18; }) xgvt{};
template <class T> constexpr Box<decltype([] {})> cbox{};
template <class T> constexpr int cpv = 0;
template <class T> constexpr decltype([] { return 19; }) cpv<T *>{};
int use_filescope_decltype_vt() { return xgvt<int>() + cbox<int>.n + cpv<int *>(); }
int use_filescope_decltype_vt_after() { return xgvt<int>() + cpv<int *>(); }

template <class T> auto dv_direct = [] { return 12; };
inline auto di_direct = [] { return 13; };
int use_direct() { return dv_direct<int>() + di_direct(); }

template <class T> auto ft_ret(T) -> decltype([] { return 14; }()) { return 14; }
template <class T> auto ft_ret_closure(T) -> decltype([] { return 15; }) { return {}; }
template <class T> int ft_param(T, decltype([] { return 16; }) l) { return l(); }
int use_sig() { return ft_ret(0) + ft_ret_closure(0)() + ft_param(0, {}); }
