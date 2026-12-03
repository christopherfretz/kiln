// [temp.explicit]/12,14 (WP-4180): after an explicit instantiation declaration
// (`extern template`), a `static constexpr` / `const` static data member or
// variable template specialization with a constant initializer on its defining
// (or sole in-class) declaration is emitted `available_externally constant`,
// while a non-`constinit`/non-`constexpr` `static inline thread_local` member
// or `thread_local` variable template is read through its `linkonce_odr` `_ZTW`
// wrapper calling an `extern_weak` `_ZTH` initializer.
//@ expect: ir
//@ std: c++20

struct S {
  int x;
  int y;
};
struct M {
  mutable int m;
};
struct D {
  int x;
  constexpr D(int v) : x(v) {}
  ~D();
};
struct Empty {};
struct TlsDtor {
  int x;
  ~TlsDtor();
};
int dyn();
extern int g;

template <class T> struct A {
  static constexpr int v = 1;
  static constexpr S s = {2, 3};
  static constexpr Empty e{};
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

int use_repro() { return *&A<int>::v + A<int>::t; }
const S *use_s() { return &A<int>::s; }
const Empty *use_e() { return &A<int>::e; }
const int *use_iv() { return &A<int>::iv; }
const int *use_ici() { return &A<int>::ici; }
const int *use_ci() { return &A<int>::ci; }
const int *use_ci_ool_init() { return &A<int>::ci_ool_init; }
const int *use_ci_ool_noinit() { return &A<int>::ci_ool_noinit; }
const int *use_ce_ool() { return &A<int>::ce_ool; }
const M *use_cem() { return &A<int>::cem; }
const D *use_cd() { return &A<int>::cd; }
const int *use_dc() { return &A<int>::dc; }
int *use_mut() { return &A<int>::mut; }
const int *use_w() { return &A<int>::w; }

int use_t_noinit() { return A<int>::t_noinit; }
int use_t_dyn() { return A<int>::t_dyn; }
int use_t_dtor() { return A<int>::t_dtor.x; }
int use_t_ci() { return A<int>::t_ci; }
const int *use_t_ce() { return &A<int>::t_ce; }
const int *use_t_cint() { return &A<int>::t_cint; }
const S *use_t_cs() { return &A<int>::t_cs; }
int use_t_noninline() { return A<int>::t_noninline; }
int use_t_noninline_dyn() { return A<int>::t_noninline_dyn; }

const int *use_vce() { return &vce<int>; }
const int *use_vc() { return &vc<int>; }
int *use_vm() { return &vm<int>; }
int use_vt() { return vt<int>; }
const int *use_vtc() { return &vtc<int>; }
int use_vt_ci() { return vt_ci<int>; }
const int *use_vt_ce() { return &vt_ce<int>; }
int *use_r() { return &A<int>::r; }
