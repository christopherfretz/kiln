// [temp.over.link]/5: the signature of a function template names
// `M<Y>::A<T>`, whose requires-expression has a requirement on `T` before
// one on `M`'s parameter. crates/kiln_codegen/tests/mangle_vs_clang.rs
// compares the names of these functions with clang 22's (clang 19 rejects
// the nested requirements).
//@ std: c++20
//@ expect: compile-ok
//@ requires: clang>=22
struct Y { char c[1]; using x = int; static constexpr int v = 1; enum E { e = 1 }; };
struct Z { char c[2]; using x = long; static constexpr int v = 2; };
struct D : Y {};
template <bool B> struct V {};
template <class U> constexpr int id(U u) { return u; }
template <class O, int N = 1> struct M {
  template <class T> using Size = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
  template <class T> using Flip = V<requires { requires sizeof(O) == 1; requires sizeof(T) == 2; }>;
  template <class T> using Val = V<requires(T t) { t.c; requires N == 1; }>;
  template <class T> using None = V<requires(T t) { t.c; requires sizeof(T) == 2; }>;
  // `id<int>(T_)` in the name has a parameter of `id`, not of the function.
  template <class T> using Call = V<requires { requires sizeof(T) == 2; requires id(1) == sizeof(O); }>;
  template <class T> int f(Size<T> *) { return 1; }
  template <class T> int written(V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }> *) { return 1; }
  static constexpr int s = sizeof(O);
  template <class T> using Member = V<requires { requires sizeof(T) == 2; requires s == 1; }>;
  template <class T> using Enm = V<requires { requires sizeof(T) == 2; requires O::e == 1; }>;
};
// The rest of the signature refers back to the member template of `M<Y>` the requirement names.
template <template <class> class X> struct Q {};
template <template <class> class X, class U> constexpr int with(U) { return sizeof(X<U>); }
template <class O> struct MemT {
  template <class U> struct N { O o; };
  template <class T> using Id = V<requires { requires sizeof(T) == 2; requires sizeof(N<T>) == 1; }>;
  template <class T> using Arg = V<requires { requires sizeof(T) == 2; requires with<N>(T()) == 1; }>;
};
template <class T> int before(typename MemT<Y>::template Id<T> *, Q<MemT<Y>::template N> *) { return 1; }
template <class T> int before(typename MemT<Y>::template Arg<T> *, Q<MemT<Y>::template N> *, int) { return 1; }
template <class T> int after(Q<MemT<Y>::template N> *, typename MemT<Y>::template Id<T> *) { return 1; }
template <class T> int after(Q<MemT<Y>::template N> *, typename MemT<Y>::template Arg<T> *, int) { return 1; }
int back = before<Z>(nullptr, nullptr) + before<Z>(nullptr, nullptr, 0) + after<Z>(nullptr, nullptr) + after<Z>(nullptr, nullptr, 0);
#define ALL(X) X(Size) X(Flip) X(Val) X(None) X(Call) X(Member) X(Enm)
#define DEF(a) template <class T> int f##a(typename M<Y>::template a<T> *) { return 1; } \
  template <class T> int g##a(T *, typename M<D, 1>::template a<T> *) { return 1; } \
  template <class T> int k##a(Y *, typename M<Y>::template a<T> *, typename M<Y>::template a<T> *, T *) { return 1; }
#define USE(a) + f##a<Z>(nullptr) + g##a<Z>(nullptr, nullptr) + k##a<Z>(nullptr, nullptr, nullptr, nullptr)
ALL(DEF)
int all = 0 ALL(USE) + M<Y>().f<Z>(nullptr) + M<Y>().written<Z>(nullptr);
// Two copies of one requires-expression in one signature.
template <class T> int two(typename M<Y>::template Size<T> *, typename M<Z>::template Size<T> *) { return 1; }
template <class T> int two(typename M<Y>::template Member<T> *, typename M<Z>::template Member<T> *, int) { return 1; }
int pair = two<Z>(nullptr, nullptr) + two<Z>(nullptr, nullptr, 0);
