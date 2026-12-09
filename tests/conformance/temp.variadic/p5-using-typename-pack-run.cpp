// [namespace.udecl]/1, [temp.variadic]/5: a pack-expanded member
// `using typename Ts::In...;` stays an `UnresolvedUsingTypename` in the class
// template and expands over the pack at instantiation:
// - pack size 1: `In::k`, `In x;`, member function param/return `In f(In)`,
//   `using Alias = In;`, nested qualifier `typename In::Deep`, member template
//   default arguments (`In::k`, `In::template Rebind<U>::m`), wrapped NNS
//   `Wrap<Ts>::In...`, nested class templates (outer and inner packs);
// - pack size 0: valid when `In` is unreferenced or only in an uninstantiated
//   member function, and external SFINAE (`typename Box<>::In`) cleanly fails;
// - pack size 2 (same entity / compatible alias): two bases aliasing the same
//   type, struct + alias to that struct, virtual and non-virtual diamond bases;
// - non-typename pack `using Ts::f...;` and inheriting constructors alongside
//   `using typename Ts::In...;`.
//@ expect: run
//@ std: c++20
//@ stdout: 7 13 11 42 42 7 9 9 11 12 7 5 1 2 3 10
#include <cstdio>

struct Base {
  struct In {
    static constexpr int k = 7;
    struct Deep { static constexpr int d = 13; };
    template <class U> struct Rebind { static constexpr int m = sizeof(U) + k; };
    int v = 0;
  };
};

template <class... Ts> struct Box : Ts... {
  using typename Ts::In...;
  static constexpr int w = In::k;
  In x{};
  In id(In a) { return a; }
  using Alias = In;
  typename In::Deep deep{};
  static constexpr int dv = In::Deep::d;
  template <class U, int N = In::k> struct M { static constexpr int v = N; };
  template <class U, int N = In::template Rebind<U>::m> struct M2 {
    static constexpr int v = N;
  };
};

static_assert(Box<Base>::w == 7);
static_assert(Box<Base>::dv == 13);
static_assert(Box<Base>::M<int>::v == 7);
static_assert(Box<Base>::M2<int>::v == 7 + sizeof(int));

// Pack size 0: valid when `In` is not instantiated; external lookup fails SFINAE.
template <class... Ts> struct EmptyOk : Ts... {
  using typename Ts::In...;
  int a = 1;
  int uninst() { return In::k; }
};
struct NoIn { char c[2]; };
template <class T> auto has_in(int) -> decltype(typename T::In{}, char{});
template <class T> NoIn has_in(long);
static_assert(sizeof(has_in<EmptyOk<>>(0)) == sizeof(NoIn));
static_assert(sizeof(has_in<EmptyOk<Base>>(0)) == sizeof(char));

// Pack size 2: compatible aliases naming the same type.
struct Shared {
  static constexpr int k = 42;
  struct Deep { static constexpr int d = 42; };
  template <class U> struct Rebind { static constexpr int m = sizeof(U) + k; };
  int v = 42;
};
struct A1 { using In = Shared; };
struct A2 { using In = Shared; };
static_assert(Box<A1, A2>::w == 42);
static_assert(Box<A1, A2>::In::k == 42);

// Pack size 2: struct in one base and compatible alias in another.
struct S1 { struct In { static constexpr int k = 7; }; };
struct S2 { using In = S1::In; };
template <class... Ts> struct SimpleBox : Ts... {
  using typename Ts::In...;
  static constexpr int w = In::k;
  In x{};
};
static_assert(SimpleBox<S1, S2>::w == 7);
static_assert(SimpleBox<S1, S2>::In::k == 7);

// Pack size 2: virtual and non-virtual diamond inheritance to same entity.
struct SharedBase { struct In { static constexpr int k = 9; }; };
struct V1 : virtual SharedBase {};
struct V2 : virtual SharedBase {};
struct NV1 : SharedBase {};
struct NV2 : SharedBase {};
static_assert(SimpleBox<V1, V2>::w == 9);
static_assert(SimpleBox<V1, V2>::In::k == 9);
static_assert(SimpleBox<NV1, NV2>::w == 9);
static_assert(SimpleBox<NV1, NV2>::In::k == 9);

// Nested class templates: outer pack and inner pack.
struct N1 { struct In { static constexpr int k = 11; }; };
struct N2 { struct In { static constexpr int k = 12; }; };
template <class... Ts> struct OuterPack {
  template <class U> struct Inner : Ts... {
    using typename Ts::In...;
    static constexpr int w = In::k;
    int a = 1;
  };
};
template <class U> struct InnerPack {
  template <class... Ts> struct Inner : Ts... {
    using typename Ts::In...;
    static constexpr int w = In::k;
    int a = 2;
  };
};
static_assert(OuterPack<N1>::Inner<int>::w == 11);
static_assert(InnerPack<int>::Inner<N2>::w == 12);

// Wrapped dependent NNS pack expansion.
template <class T> struct Wrap { using In = typename T::In; };
template <class... Ts> struct WrappedBox : Wrap<Ts>... {
  using typename Wrap<Ts>::In...;
  static constexpr int w = In::k;
};
static_assert(WrappedBox<Base>::w == 7);

// Alongside non-typename pack `using Ts::f...;` and inheriting constructors.
struct F1 {
  struct In { static constexpr int k = 5; };
  int val = 0;
  F1() = default;
  F1(int v) : val(v) {}
  int f(int x) { return x + 1; }
};
struct F2 {
  using In = F1::In;
  F2() = default;
  int f(double x) { return int(x) + 2; }
};
template <class... Ts> struct Mixed : Ts... {
  using typename Ts::In...;
  using Ts::f...;
  using Ts::Ts...;
  static constexpr int w = In::k;
};
static_assert(Mixed<F1, F2>::w == 5);

int main() {
  Box<Base> b;
  b.x.v = 11;
  Box<Base>::Alias y = b.id(b.x);
  EmptyOk<> e;
  OuterPack<>::Inner<int> oe;
  InnerPack<int>::Inner<> ie;
  Mixed<F1, F2> m(10);
  std::printf("%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n",
              Box<Base>::w, Box<Base>::dv, y.v,
              Box<A1, A2>::w, Box<A1, A2>::In::k,
              SimpleBox<S1, S2>::w,
              SimpleBox<V1, V2>::w, SimpleBox<NV1, NV2>::w,
              OuterPack<N1>::Inner<int>::w, InnerPack<int>::Inner<N2>::w,
              WrappedBox<Base>::w, Mixed<F1, F2>::w,
              e.a + oe.a - 1, m.f(1), m.f(1.0) + ie.a - 2, m.val);
}
