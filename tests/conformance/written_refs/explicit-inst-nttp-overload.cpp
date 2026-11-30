// Written-reference rows and written-expression attachment for non-type
// template arguments naming an overload set or function template across
// explicit instantiations, extern template, explicit specializations,
// ordinary template-ids, partial specializations, and default template
// arguments (spec/ast.md §5.11, §8.3, §18.4, WP-3826).
//@ written-refs: explicit-inst-nttp-overload.refs
int f(int);
int f(double);
int f_single(int);

struct C {
  int m(int);
  int m(double);
};

template <class T> int g(T);
template <class T> int h(T);
template <class T> int h(T, int);

struct Box {
  int (C::*p)(int);
};
struct Outer {
  Box b;
};

namespace ns {
int nf(int);
int nf(double);
struct NC {
  int nm(int);
  int nm(double);
};
} // namespace ns

// Explicit instantiations (function templates): plain overload set, single
// function, address-of, member pointer, cast, class-NTTP initializer
// (direct, nested, braced-init-list), bare template, overloaded template-id,
// reference NTTP, qualified spellings, member function template, and
// overloaded candidate function templates.
template <int (*P)(int)> int ei() { return 0; }
template int ei<f>();

template <int (*P)(int)> int ei_single() { return 0; }
template int ei_single<f_single>();

template <int (*P)(int)> int ei_addr() { return 0; }
template int ei_addr<&f>();

template <int (C::*P)(int)> int em() { return 0; }
template int em<&C::m>();

template <int (*P)(int)> int eg() { return 0; }
template int eg<static_cast<int (*)(int)>(&g<int>)>();

template <int (*P)(int)> int eg_bare() { return 0; }
template int eg_bare<g>();

template <int (*P)(int)> int eg_ovl() { return 0; }
template int eg_ovl<h<int>>();

template <int (&R)(int)> int er() { return 0; }
template int er<f>();

template <Box B> int eb() { return 0; }
template int eb<Box{&C::m}>();

template <Outer O> int eo() { return 0; }
template int eo<Outer{Box{&C::m}}>();

template <Box B> int eb_brace() { return 0; }
template int eb_brace<{&C::m}>();

template <Outer O> int eo_brace() { return 0; }
template int eo_brace<{{&C::m}}>();

struct Host {
  template <int (*P)(int)> int mf() { return 0; }
  template <int (ns::NC::*P)(int)> int mm() { return 0; }
};
template int Host::mf<ns::nf>();
template int Host::mm<&ns::NC::nm>();

template <int (*P)(double)> int pick(double) { return 1; }
template <int (*P)(int)> int pick() { return 2; }
template int pick<ns::nf>();

// extern template & explicit specializations.
template <int (*P)(int)> int eext() { return 0; }
extern template int eext<ns::nf>();

template <int (ns::NC::*P)(int)> int eext_m() { return 0; }
extern template int eext_m<&ns::NC::nm>();

template <int (*P)(int)> int espec() { return 0; }
template <> int espec<f>() { return 1; }
template <> int espec<ns::nf>() { return 2; }

template <int (ns::NC::*P)(int)> int espec_m() { return 0; }
template <> int espec_m<&ns::NC::nm>() { return 3; }

// Class template & variable template explicit instantiations.
template <int (*P)(int)> struct Si {};
template struct Si<f>;
template <int (C::*P)(int)> struct Sm {};
template struct Sm<&C::m>;
template <int (*P)(int)> struct Sg {};
template struct Sg<static_cast<int (*)(int)>(&g<int>)>;
template <Box B> struct Sb {};
template struct Sb<Box{&C::m}>;

template <int (*P)(int)> int vi = 1;
template int vi<f>;
template <int (C::*P)(int)> int vm = 1;
template int vm<&C::m>;

// Ordinary call naming overload sets as NTTP arguments.
int ord_call() { return ei<f>() + em<&C::m>(); }

// Partial specialization argument lists.
template <class T, int (*P)(int)> struct Pf {};
template <class T> struct Pf<T, f> {};
template <class T, int (C::*P)(int)> struct Pm {};
template <class T> struct Pm<T, &C::m> {};
template <class T, int (*P)(int)> struct Pg {};
template <class T> struct Pg<T, static_cast<int (*)(int)>(&g<int>)> {};
template <class T, Box B> struct Pb {};
template <class T> struct Pb<T, Box{&C::m}> {};

// Default template arguments (instantiated).
template <int (*P)(int) = f> struct Df {};
template <int (C::*P)(int) = &C::m> struct Dm {};
template <int (*P)(int) = static_cast<int (*)(int)>(&g<int>)> struct Dg {};
template <Box B = Box{&C::m}> struct Db {};
Df<> use_df;
Dm<> use_dm;
Dg<> use_dg;
Db<> use_db;

template <int (*P)(int) = f> int df_fn() { return 0; }
template int df_fn<>();
