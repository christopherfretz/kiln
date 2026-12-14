// [temp.dep.constexpr]/5, [temp.alias]/2: a template argument that binds a
// templated object or function with static storage duration by address is
// dependent through the substitution of an alias template (`AR<s>` with
// `using AR = R<r>`, also of an alias of an alias or an alias with a
// template template parameter), for a template template parameter
// (`TT<s>`, also bound to an alias template), and for a placeholder
// parameter given an array or function (`AV<arr>` with `template<auto>`,
// `template<decltype(auto)>`, after a type parameter, a variable
// template). Each specialization names its own object. Kiln shared the
// template definition's object for the alias and placeholder forms and
// left `TT<s>` dependent in the instantiated body. A constant passed by
// value (`AV<N>`, `TT<N>`) stays one value for every specialization.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: ok
#include <cstdio>
template <int &P> struct R { static int *get() { return &P; } };
template <const int &P> struct RC { static const int *get() { return &P; } };
template <int *P> struct RP { static int *get() { return P; } };
template <auto V> struct AV { static auto get() { return V; } };
template <decltype(auto) V> struct DA { static auto get() { return V; } };
template <class U, auto V> struct UA { static auto get() { return V; } };
template <int V> struct TV { static int get() { return V; } };
template <int &r> using AR = R<r>;
template <const int &r> using AC = RC<r>;
template <auto v> using AA = AV<v>;
template <auto v> using AAA = AA<v>;
template <int *p> using AP = RP<p>;
template <template <int &> class TT, int &r> using ATT = TT<r>;
template <int n> using ATV = TV<n>;
template <int &r> int *vt = &r;
template <auto v> auto va = v;

// K follows another parameter: clang 19 confuses the first parameter of
// the enclosing template with an alias template's first parameter.
template <class, int K> auto a1() { static int s = K; return AR<s>{}; }
template <class, int K> auto a2() { static const int cs = K; return AC<cs>{}; }
template <class, int K> auto a3() { static int arr[2] = {K, K}; return AAA<arr>{}; }
template <class, int K> auto a4() { static int s = K; return ATT<R, s>{}; }
template <class, int K> auto a5() { static int arr[2] = {K, K}; return AP<arr>{}; }
template <template <int &> class TT, int K> auto t1() { static int s = K; return TT<s>{}; }
template <template <const int &> class TT> struct W {
  template <int K> static auto f() { static const int cs = K; return TT<cs>{}; }
};
template <template <auto> class TT, int K> auto t2() { static int arr[2] = {K, K}; return TT<arr>{}; }
template <class, int K> auto p1() { static int arr[2] = {K, K}; return AV<arr>{}; }
template <class, int K> auto p2() { static int arr[2] = {K, K}; return DA<arr>{}; }
template <class, int K> auto p3() { static int arr[2] = {K, K}; return UA<int, arr>{}; }
template <class, int K> int *p4() { static int arr[2] = {K, K}; return va<arr>; }
template <class, int K> int *p5() { static int s = K; return vt<s>; }
template <int K> int tf() { return K; }
template <class, int K> auto p6() { return AV<tf<K>>{}; }
template <class, int K> auto v1() { static constexpr int N = 5; return AV<N>{}; }
template <template <int> class TT, int K> auto v2() { static constexpr int N = 6; return TT<N>{}; }
template <class, int K> auto v3() { static constexpr int N = 7; return ATV<N>{}; }
template <int K> struct C {
  static int m;
  static const int cm;
  static int arr[2];
  static int sf() { return K; }
  using A = AR<m>;
  using B = AC<cm>;
  using P = AV<arr>;
  using Q = AV<sf>;
  using D = DA<arr>;
};
template <int K> int C<K>::m = K;
template <int K> const int C<K>::cm = K;
template <int K> int C<K>::arr[2] = {K, K};

#define DIFFER(f) static_assert(!__is_same(decltype(f<void, 1>()), decltype(f<void, 2>())))
DIFFER(a1);
DIFFER(a2);
DIFFER(a3);
DIFFER(a4);
DIFFER(a5);
static_assert(!__is_same(decltype(W<RC>::f<1>()), decltype(W<RC>::f<2>())));
DIFFER(p1);
DIFFER(p2);
DIFFER(p3);
DIFFER(p6);
static_assert(!__is_same(decltype(t1<R, 1>()), decltype(t1<R, 2>())));
static_assert(!__is_same(decltype(t1<AR, 1>()), decltype(t1<AR, 2>())));
static_assert(!__is_same(decltype(t2<AV, 1>()), decltype(t2<AV, 2>())));
static_assert(__is_same(decltype(a1<void, 1>()), decltype(a1<void, 1>())));
static_assert(__is_same(decltype(v1<void, 1>()), decltype(v1<void, 2>())));
static_assert(__is_same(decltype(v1<void, 1>()), AV<5>));
static_assert(__is_same(decltype(v2<TV, 1>()), decltype(v2<TV, 2>())));
static_assert(__is_same(decltype(v2<TV, 1>()), TV<6>));
static_assert(__is_same(decltype(v3<void, 1>()), decltype(v3<void, 2>())));
static_assert(__is_same(decltype(v3<void, 1>()), TV<7>));
static_assert(!__is_same(C<1>::A, C<2>::A));
static_assert(__is_same(C<1>::A, R<C<1>::m>));
static_assert(!__is_same(C<1>::B, C<2>::B));
static_assert(__is_same(C<1>::B, RC<C<1>::cm>));
static_assert(!__is_same(C<1>::P, C<2>::P));
static_assert(__is_same(C<1>::P, AV<C<1>::arr>));
static_assert(!__is_same(C<1>::Q, C<2>::Q));
static_assert(__is_same(C<1>::Q, AV<C<1>::sf>));
static_assert(!__is_same(C<1>::D, C<2>::D));

// Each specialization's argument is its own object: it holds K.
static bool holds(const int *p, int k) { return *p == k; }
int main() {
  bool ok = holds(a1<void, 1>().get(), 1) && holds(a1<void, 2>().get(), 2) &&
            holds(a2<void, 1>().get(), 1) && holds(a2<void, 2>().get(), 2) &&
            holds(a3<void, 1>().get(), 1) && holds(a3<void, 2>().get(), 2) &&
            holds(a4<void, 1>().get(), 1) && holds(a4<void, 2>().get(), 2) &&
            holds(a5<void, 1>().get(), 1) && holds(a5<void, 2>().get(), 2) &&
            holds(t1<R, 1>().get(), 1) && holds(t1<R, 2>().get(), 2) &&
            holds(t1<AR, 2>().get(), 2) &&
            holds(W<RC>::f<1>().get(), 1) && holds(W<RC>::f<2>().get(), 2) &&
            holds(t2<AV, 1>().get(), 1) && holds(t2<AV, 2>().get(), 2) &&
            holds(p1<void, 1>().get(), 1) && holds(p1<void, 2>().get(), 2) &&
            holds(p2<void, 1>().get(), 1) && holds(p2<void, 2>().get(), 2) &&
            holds(p3<void, 1>().get(), 1) && holds(p3<void, 2>().get(), 2) &&
            holds(p4<void, 1>(), 1) && holds(p4<void, 2>(), 2) && holds(p5<void, 1>(), 1) && holds(p5<void, 2>(), 2) &&
            p6<void, 1>().get()() == 1 && p6<void, 2>().get()() == 2 &&
            v1<void, 1>().get() == 5 && v2<TV, 1>().get() == 6 &&
            v3<void, 2>().get() == 7 &&
            holds(C<1>::A::get(), 1) && holds(C<2>::A::get(), 2) &&
            holds(C<1>::B::get(), 1) && holds(C<2>::B::get(), 2) &&
            holds(C<1>::P::get(), 1) && holds(C<2>::P::get(), 2) &&
            C<1>::Q::get()() == 1 && C<2>::Q::get()() == 2 &&
            holds(C<1>::D::get(), 1) && holds(C<2>::D::get(), 2);
  std::printf("%s\n", ok ? "ok" : "BAD");
}
