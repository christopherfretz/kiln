// The initializers of use-template*-run.cpp: array bounds and offsetof
// indices with a source location, in default member initializers and
// default arguments that an instantiation substitutes. All are written
// above line 1000 and used from line 1000 on (use-template.inc).
#ifndef USE_TEMPLATE_H
#define USE_TEMPLATE_H
#ifdef USE_SOURCE_LOCATION
#include <source_location>
constexpr int line(std::source_location s = std::source_location::current()) { return (int)s.line(); }
#else
constexpr int line(int l = __builtin_LINE()) { return l; }
#endif
struct S { int k, v[8]; };
struct Pair { int o, l; };
// Four elements, those the list leaves out included.
template <class T> constexpr int four(T *p) {
  int r = (int)p[0] * 1000 + (int)p[1] * 100 + (int)p[2] * 10 + (int)p[3];
  delete[] p;
  return r;
}
// An element that counts what a delete[] destroys, so the bound.
struct Count {
  static inline int destroyed;
  int v = 0;
  constexpr Count() {}
  constexpr Count(int x) : v(x) {}
  ~Count() { ++destroyed; }
};
template <class T> int count(T *p) {
  Count::destroyed = 0;
  delete[] p;
  return Count::destroyed;
}
// 12 with the use's index, 8 with the one of the place it is written in.
#define OFFSET(T) __builtin_offsetof(T, v[line() < 1000 ? 1 : 2])
// 7800 with the use's bound, too short with the other one.
#define LARGER(T) four(new T[line() < 1000 ? 2 : 4]{7, 8})
#define SMALLER(T) four(new T[line() < 1000 ? 6 : 4]{7, 8})
#line 100
// A class template, whose initializers do not depend on it or do.
template <class T> struct Plain { int o = OFFSET(S), l = LARGER(int), s = SMALLER(int); };
template <class T, class U> struct Member { int o = OFFSET(T), l = LARGER(U), s = SMALLER(U); };
template <class T, class U> struct Braced { int o{OFFSET(T)}, l{LARGER(U)}, s{SMALLER(U)}; Pair p = {OFFSET(T), LARGER(U)}, q{OFFSET(T), SMALLER(U)}; };
template <class T> struct Bound { int l = four(new T[line() < 1000 ? sizeof(T) / 2 : sizeof(T)]{7, 8}); };
template <class T> struct Element { int l = four(new T[line() < 1000 ? 2 : 4]{T(7), sizeof(T) * 2}); };
template <class T> struct Text { int l = four(new T[line() < 1000 ? 2 : 4]{"\7"}); };
template <class T> struct Anonymous { union { int o = OFFSET(T); char c; }; };
template <class T, class U> struct Constructed {
  int o = OFFSET(T), l = LARGER(U), s = SMALLER(U);
#line 1000
  constexpr Constructed() {}
};
#line 130
// The bound itself, by the elements that are destroyed.
template <class T> struct Larger { int n = count(new T[line() < 1000 ? 2 : 4]{7, 8}); };
template <class T> struct Smaller { int n = count(new T[line() < 1000 ? 6 : 4]{7, 8}); };
template <class T> int larger(T, int n = count(new T[line() < 1000 ? 2 : 4]{7, 8})) { return n; }
template <class T> int smaller(T, int n = count(new T[line() < 1000 ? 6 : 4]{7, 8})) { return n; }
// Default arguments: a function template, members, a constructor.
template <class T, class U> constexpr int function(T, U, int o = OFFSET(T), int l = LARGER(U), int s = SMALLER(U)) { return o + l + s; }
template <class T, class U> constexpr int listed(T, U, Pair p = {OFFSET(T), LARGER(U)}) { return p.o + p.l; }
struct Class {
  template <class T, class U> static constexpr int member(T, U, int o = OFFSET(T), int l = LARGER(U), int s = SMALLER(U)) { return o + l + s; }
};
template <class T> struct Template {
  int v;
  constexpr Template(int o = OFFSET(T)) : v(o) {}
  template <class U> constexpr Template(U *, int l = LARGER(U)) : v(l) {}
  static constexpr int member(int o = OFFSET(T)) { return o; }
  template <class U> static constexpr int nested(U, int o = OFFSET(T), int l = LARGER(U)) { return o + l; }
};
// An initializer that uses another one.
template <class T, class U> struct Outer { Member<T, U> m = {}; int f = function(T{}, U{}); };
// Lambdas and local classes; the last line uses them.
template <class T, class U> constexpr int lambda() {
  auto f = [](int o = OFFSET(T), int l = LARGER(U), int s = SMALLER(U)) { return o + l + s; };
#line 1000
  return f();
}
#line 200
inline constexpr auto generic = [](auto t, auto u, int o = OFFSET(decltype(t)), int l = LARGER(decltype(u)), int s = SMALLER(decltype(u))) { return o + l + s; };
template <class T, class U> constexpr int local() {
  struct L { int o = OFFSET(T), l = LARGER(U), s = SMALLER(U); };
#line 1000
  return L{}.o + L{}.l + L{}.s;
}
#line 210
template <class T, class U> constexpr int local_constructor() {
  struct L {
    int o = OFFSET(T), l = LARGER(U), s = SMALLER(U);
#line 1000
    constexpr L() {}
  };
  return L().o + L().l + L().s;
}
#line 220
template <class T, class U> constexpr int local_member() {
  struct L { static constexpr int f(int o = OFFSET(T), int l = LARGER(U), int s = SMALLER(U)) { return o + l + s; } };
#line 1000
  return L::f();
}
#line 240
// A variable that the initializer instantiates; it has its own index.
template <class T> constexpr int fixed = __builtin_offsetof(T, v[1]);
template <class T> struct Around { int o = OFFSET(T) + fixed<T>; };
// Used here and after line 1000, one initializer with two values.
template <class T, class U> struct Twice { int o = OFFSET(T); U s = four(new U[line() < 1000 ? 5 : 4]{7, 8}); };
constexpr int early_offset() { return Twice<S, int>{}.o; }
constexpr int early_new() { return Twice<S, int>{}.s; }
#endif
