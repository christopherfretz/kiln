// [temp.over.link]/5: the signature of a function template names
// `M<Y>::A<T>`, whose requires-expression has a requirement on `T` before
// one on `M`'s parameter. crates/kiln_codegen/tests/mangle_vs_clang.rs
// compares the names of these functions with clang 22's (clang 19 rejects
// the nested requirements).
//@ std: c++20
//@ expect: compile-ok
//@ requires: clang>=22
struct Y { char c[1]; using x = int; static constexpr int v = 1; };
struct Z { char c[2]; using x = long; static constexpr int v = 2; };
struct D : Y {};
template <bool B> struct V {};
template <class O, int N = 1> struct M {
  template <class T> using Size = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
  template <class T> using Flip = V<requires { requires sizeof(O) == 1; requires sizeof(T) == 2; }>;
  template <class T> using Val = V<requires(T t) { t.c; requires N == 1; }>;
  template <class T> using None = V<requires(T t) { t.c; requires sizeof(T) == 2; }>;
  template <class T> int f(Size<T> *) { return 1; }
};
#define ALL(X) X(Size) X(Flip) X(Val) X(None)
#define DEF(a) template <class T> int f##a(typename M<Y>::template a<T> *) { return 1; } \
  template <class T> int g##a(T *, typename M<D, 1>::template a<T> *) { return 1; } \
  template <class T> int k##a(Y *, typename M<Y>::template a<T> *, typename M<Y>::template a<T> *, T *) { return 1; }
#define USE(a) + f##a<Z>(nullptr) + g##a<Z>(nullptr, nullptr) + k##a<Z>(nullptr, nullptr, nullptr, nullptr)
ALL(DEF)
int all = 0 ALL(USE) + M<Y>().f<Z>(nullptr);
