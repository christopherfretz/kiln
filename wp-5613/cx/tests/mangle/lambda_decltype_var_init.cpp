// Itanium mangling (WP-3956): lambdas inside `decltype(...)` and
// `noexcept(...)` in variable initializers, NSDMIs, and default arguments do
// not take the variable/field/parameter as their mangling context, while
// direct lambdas, `sizeof`, and function-template signature lambdas keep theirs.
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

namespace ns {
template <class T> auto ne_ns = noexcept([] { return 24; }());
template <class T> auto ndv = decltype([] { return 11; }){};
template <class T> using A = decltype([] { return 3; });
template <class T> decltype([] { return 1; }) vt{};
template <class T> constexpr decltype([] { return 4; }) xvt{};
template <class T> auto d_after_vt = decltype([] { return 9; }){};
}
template <class T> int call_d_after_vt() { return ns::d_after_vt<T>(); }
int use_ndv() { return ns::ne_ns<int> + ns::ndv<int>(); }
int use_alias_noninline() { return ns::A<int>{}(); }
inline int use_alias_inline() { return ns::A<int>{}(); }
int call_alias_inline() { return use_alias_inline(); }
int use_vt_decltype() { return ns::vt<int>() + call_d_after_vt<int>(); }
int use_xvt_decltype() { return ns::xvt<int>(); }
int use_xvt_decltype_after() { return ns::xvt<int>(); }
inline int use_vt_decltype_inline() { return ns::vt<double>(); }
int call_vt_decltype_inline() { return use_vt_decltype_inline(); }

template <class T> decltype([] { return 1; }) gvt{};
template <class T> struct Box {
  int n = 0;
};
template <class T> Box<decltype([] {})> counter{};
template <class T> int pv = 0;
template <class T> decltype([] { return 2; }) pv<T *>{};
int use_filescope_vt() { return gvt<int>() + counter<int>.n + pv<int *>(); }

template <class T> auto dv_direct = [] { return 12; };
inline auto di_direct = [] { return 13; };
int use_direct() { return dv_direct<int>() + di_direct(); }

inline auto v_sz = (sizeof([] { return 1; }), [] { return 2; });
inline auto v_noex = (noexcept([] { return 1; }()), [] { return 2; });
inline auto v_dt = (decltype([] { return 1; }){}, [] { return 2; });
int use_seq() { return v_sz() + v_noex() + v_dt(); }

inline int use_sl() {
  static auto sl = decltype([] { return 14; }){};
  return sl();
}
int call_sl() { return use_sl(); }

template <class T> struct TNsdmi {
  int x = decltype([] { return 15; }){}();
};
int use_tnsdmi() {
  TNsdmi<int> n;
  return n.x;
}

template <class T> auto ft_ret(T) -> decltype([] { return 16; }()) { return 16; }
template <class T> auto ft_ret_closure(T) -> decltype([] { return 17; }) { return {}; }
template <class T> int ft_param(T, decltype([] { return 18; }) l) { return l(); }
int use_sig() { return ft_ret(0) + ft_ret_closure(0)() + ft_param(0, {}); }
