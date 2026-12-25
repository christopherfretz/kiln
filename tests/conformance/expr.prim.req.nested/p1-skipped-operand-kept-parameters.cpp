// [expr.prim.req.nested]/1, [temp.constr.op]/2, /3: while a template is
// substituted whose result is still a template, a nested requirement that
// names a kept parameter is not substituted in part: the operand to skip is
// known only with the final arguments. `Bad<X>` is never instantiated. clang
// 22 and GCC 13, 14 and 16.1 accept (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 instantiates or evaluates some skipped operands
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> constexpr bool no() { return false; }
template <class T> constexpr bool no_v = false;
template <class T> struct No { static constexpr bool value = false; };
template <class T> concept Any = sizeof(T) > 0;
template <bool> struct B {};

// The left operand is a call, a variable template, a static data member.
template <class T> constexpr bool call() {
  return [](auto x) { return requires { requires no<T>() && sizeof(Bad<T>) > sizeof(x); }; }(1);
}
template <class T> constexpr bool variable() {
  return [](auto x) { return requires { requires no_v<T> && sizeof(Bad<T>) > sizeof(x); }; }(1);
}
template <class T> constexpr bool member() {
  return [](auto x) { return requires { requires !No<T>::value || sizeof(Bad<T>) > sizeof(x); }; }(1);
}
template <class T> constexpr bool outer_only() {
  return [](auto) { return requires { requires no<T>() && sizeof(Bad<T>) > 0; }; }(1);
}
static_assert(!call<X>() && !variable<X>() && member<X>() && !outer_only<X>());

// Every form of left operand, in a generic lambda.
template <class T, bool N = false> constexpr bool forms() {
  return [](auto x) {
    return requires { requires (sizeof(T) == 99) && (sizeof(Bad<T>) > sizeof(x)); }
        || requires { requires ('a' == 'b') && (sizeof(Bad<T>) > sizeof(x)); }
        || requires { requires (!__is_empty(T)) && (sizeof(Bad<T>) > sizeof(x)); }
        || requires { requires (noexcept(throw T())) && (sizeof(Bad<T>) > sizeof(x)); }
        || requires { requires (requires { typename T::q; }) && (sizeof(Bad<T>) > sizeof(x)); }
        || requires { requires ((bool)(sizeof(T) == 99)) && (sizeof(Bad<T>) > sizeof(x)); }
        || requires { requires (bool(sizeof(T) == 99)) && (sizeof(Bad<T>) > sizeof(x)); }
        || requires { requires (static_cast<bool>(sizeof(T) == 99)) && (sizeof(Bad<T>) > sizeof(x)); }
        || requires { requires (sizeof(T) == 1 ? false : true) && (sizeof(Bad<T>) > sizeof(x)); }
        || requires { requires (N) && (sizeof(Bad<T>) > sizeof(x)); };
  }(1);
}
static_assert(!forms<X>());

// A nested generic lambda, a capture, locals of the lambda body.
template <class T> constexpr bool nested() {
  return [](auto x) {
    return [&](auto y) { return requires { requires no<T>() && sizeof(Bad<T>) > sizeof(x) + sizeof(y); }; }(x);
  }(1);
}
template <class T> constexpr bool locals() {
  return [](auto x) {
    constexpr int n = sizeof(x);
    auto v = x;
    struct L { char c[n]; };
    return requires { requires no<T>() && sizeof(Bad<T>) > n; }
        || requires { requires no<T>() && sizeof(Bad<T>) > sizeof(v); }
        || requires { requires no<T>() && sizeof(Bad<T>) > sizeof(L); };
  }(1);
}
static_assert(!nested<X>() && !locals<X>());

// Member templates of a class template, a default template argument, an alias
// template named with one dependent argument.
template <class T> struct M {
  template <class U> using A = B<requires { requires no<T>() && (sizeof(Bad<T>) > sizeof(U)); }>;
  template <class U, bool V = requires { requires no<T>() && (sizeof(Bad<T>) > sizeof(U)); }>
  static constexpr bool g(U) { return V; }
  template <class U> static B<requires { requires no<T>() || sizeof(U) == 4; }> s(U);
};
static_assert(__is_same(M<X>::A<int>, B<false>) && !M<X>::g(1));
static_assert(__is_same(decltype(M<X>::s(1)), B<true>) && __is_same(decltype(M<X>::s('a')), B<false>));
template <class T, class U> using Al = char[requires { requires no<T>() && (sizeof(Bad<T>) > sizeof(U)); } ? 1 : 2];
template <class V> struct E { Al<X, V> *p; };
static_assert(sizeof(*E<int>().p) == 2);
template <class T, class U, bool V = requires { requires no<T>() && (sizeof(Bad<T>) > sizeof(U)); }>
struct D { static constexpr bool v = V; };
template <class V> struct F { static constexpr bool v = D<X, V>::v; };
static_assert(!F<int>::v);

// The left operand does not substitute: the right one decides.
template <class T> constexpr bool left_fails() {
  return [](auto y) { return requires { requires sizeof(typename T::q) > 0 || sizeof(y) == 4; }; }(1);
}
template <class T> constexpr bool left_fails_concept() {
  return [](auto y) { return requires { requires sizeof(typename T::q) > 0 || Any<decltype(y)>; }; }(1);
}
static_assert(left_fails<X>() && left_fails_concept<X>());

// The class or function is no template any more, whatever its member templates
// and generic lambdas are, and in either order.
template <class T> struct Before {
  static_assert(!requires { requires no<T>() && sizeof(Bad<T>) > 0; });
  template <class U> void g(U);
};
template <class T> struct After {
  template <class U> void g(U);
  static_assert(!requires { requires no<T>() && sizeof(Bad<T>) > 0; });
};
template <class T> struct Members {
  template <class U> static constexpr int v = 1;
  template <class U> using A = U;
  template <class U, class V> struct N {};
  template <class U> struct N<U, int> {};
  template <class U> friend void ff(U);
  int b : requires { requires no<T>() && sizeof(Bad<T>) > 0; } ? 1 : 2;
  enum { e = requires { requires no<T>() && sizeof(Bad<T>) > 0; } };
};
template struct Before<X>;
template struct After<X>;
template struct Members<X>;
template <class T> constexpr bool lambda_before() {
  bool r = requires { requires no<T>() && sizeof(Bad<T>) > 0; };
  auto l = []<template <class> class TT>(TT<int>) {};
  (void)l;
  return r;
}
template <class T> constexpr bool lambda_after() {
  auto l = []<template <class> class TT>(TT<int>) {};
  auto k = []<class U, U V>(B<true>) {};
  (void)l, (void)k;
  return requires { requires no<T>() && sizeof(Bad<T>) > 0; };
}
static_assert(!lambda_before<X>() && !lambda_after<X>());

// Two specializations of one pattern keep their own arguments.
template <class T> struct Two {
  template <class U> using A = B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }>;
  template <class U> static auto g(U) -> B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }>;
};
static_assert(__is_same(Two<X>::A<int>, B<true>) && __is_same(Two<int>::A<int>, B<false>));
static_assert(__is_same(decltype(Two<X>::g(1)), B<true>) && __is_same(decltype(Two<int>::g(1)), B<false>));
template <class V> struct Both { Al<X, V> *p; D<X, V> d; D<int, V> e; };
static_assert(sizeof(Both<int>) > 0);
