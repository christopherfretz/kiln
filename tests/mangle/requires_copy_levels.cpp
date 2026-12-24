// Mangling differential: a requires-expression of an alias template of a
// class template specialization in a function's signature (spec/abi.md
// §8.16, WP-5676). The enclosing template's parameter is written as its
// argument (`typename O::x` as the type it is, `sizeof(O)` as its value),
// the function's own with its depth there, and the substitution
// candidates are shared with the rest of the signature. The forms with a
// nested requirement on `T`, which clang 19 rejects, are in
// tests/conformance/expr.prim.req.general/p5-requirement-copy-names-run.cpp.

struct Y { char c[1]; using x = int; static constexpr int v = 1; };
struct Z { char c[2]; using x = long; static constexpr int v = 2; };
struct D : Y {};
template <bool B> struct V {};
template <class T> struct Box {};
template <class T, class U> concept Sm = sizeof(T) < sizeof(U);
template <class O, int N = 1> struct M {
  template <class T> using Parm = V<requires(T t, O o) { t.c; o.c; }>;
  template <class T> using SizeP = V<requires(T t, O o) { t.c; sizeof(o); sizeof(O *); alignof(O); }>;
  template <class T> using Name = V<requires(T t) { t.c; typename O::x; }>;
  template <class T> using NameP = V<requires(T t, typename O::x *p) { t.c; *p; }>;
  template <class T> using Tmp = V<requires(T t, Box<O> *b) { t.c; b; }>;
  template <class T> using Ptr = V<requires(T t, O *p, const O &r, O &&q) { t.c; p; r; q; }>;
  template <class T> using Comp = V<requires(T t, O o) { { t.c } -> Sm<O>; { o.c } noexcept; }>;
  template <class T> using Cast = V<requires(T t) { t.c; O(); static_cast<O *>(nullptr); O{}; }>;
  template <class T> using Mem = V<requires(T t) { t.c; O::v; }>;
  template <class T> using Two = V<requires(T *t, T *u, O *p, O *q) { t; u; p; q; }>;
};
#define ALL(X) X(Parm) X(SizeP) X(Name) X(NameP) X(Tmp) X(Ptr) X(Comp) X(Cast) X(Mem) X(Two)
#define DEF(a) template <class T> int f##a(typename M<Y>::template a<T> *) { return 1; } \
  template <class T> int g##a(T *, typename M<D, 1>::template a<T> *) { return 1; } \
  template <class T> int k##a(Y *, typename M<Y>::template a<T> *, typename M<Y>::template a<T> *, T *) { return 1; }
#define USE(a) + f##a<Z>(nullptr) + g##a<Z>(nullptr, nullptr) + k##a<Z>(nullptr, nullptr, nullptr, nullptr)
ALL(DEF)
int all = 0 ALL(USE);
