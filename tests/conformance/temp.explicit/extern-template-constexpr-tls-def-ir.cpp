// [temp.explicit]/12,14 (WP-4180): explicit instantiation definition TU paired
// with `extern-template-constexpr-tls-ir.cpp`; verifies matching `weak_odr`
// COMDAT globals, `weak_odr hidden` `_ZTW` wrappers, and `weak_odr` `_ZTH`
// aliases for dynamic-init and destructed `thread_local` members.
//@ expect: ir
//@ std: c++20

struct S {
  int x;
  int y;
};
struct TlsDtor {
  int x;
  ~TlsDtor();
};
int dyn();

template <class T> struct A {
  static constexpr int v = 1;
  static constexpr S s = {2, 3};
  static inline thread_local int t = 0;
  static inline thread_local int t_noinit;
  static inline thread_local int t_dyn = dyn();
  static inline thread_local TlsDtor t_dtor = {1};
  static inline thread_local constinit int t_ci = 5;
  static constexpr thread_local int t_ce = 6;
  static thread_local int t_noninline;
  static thread_local int t_noninline_dyn;
};

template <class T> thread_local int A<T>::t_noninline = 14;
template <class T> thread_local int A<T>::t_noninline_dyn = dyn();

template <class T> constexpr int vce = 21;
template <class T> thread_local int vt = 24;
template <class T> thread_local int vt_dyn = dyn();

template struct A<int>;
template constexpr int vce<int>;
template thread_local int vt<int>;
template thread_local int vt_dyn<int>;
