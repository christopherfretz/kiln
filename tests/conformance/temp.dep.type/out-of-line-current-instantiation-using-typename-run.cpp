// [temp.dep.type]/1-2, [temp.res.general], [namespace.udecl]/1,
// [temp.variadic]/5: an out-of-line member definition whose return type,
// parameter type, static data member type, or nested qualifier writes
// `typename Box<T>::In` — where `In` is a dependent `using typename T::In;`
// (or pack-expanded `using typename Ts::In...;`) member of the current
// instantiation — names the same `UnresolvedUsing` type as unqualified `In`
// inside `Box<T>`.
//@ expect: run
//@ std: c++20
//@ stdout: 7 7 7 7 7 7 7 7 13 42 11 11 11 7 19 23 29 7 7 42 42 13 1 2
#include <cstdio>

struct Base {
  struct In {
    static constexpr int k = 7;
    struct Sub { int d = 13; };
    template <class U> struct Rebind {
      using type = U;
      int m = 42;
    };
    int v = 7;
  };
  template <class X> struct OuterRebind { X x; };
};

template <class X> struct Wrap { X x; };

// Uninstantiated check: `In` and `typename T::In` are distinct dependent types.
template <class T> struct DistinctOverload : T {
  using typename T::In;
  int over(In);
  int over(typename T::In);
};

// 1. Plain `using typename T::In;` with all out-of-line forms.
template <class T> struct Box : T {
  using typename T::In;
  In g(In);
  In g_qual_param(In);
  In g_implicit_typename(In);
  In g_renamed(In);
  const In& ref(const In&);
  In* ptr(In*);
  Wrap<In> wrap(Wrap<In>);
  In (*fp(In))(In);
  auto tr(In) -> In;
  static In s;
  template <class U> In tm(In, U);
  typename In::Sub sub(typename In::Sub);
  template <class U> typename In::template Rebind<U> rb(U);
  template <class U> typename In::template Rebind<U>::type rb_type(U);
  typename T::template OuterRebind<In> outer_rb(In);
  int nx() noexcept(In::k == 7);

  struct Inner {
    In f(In);
  };
};

template <class T> struct OuterHost {
  struct InnerUsing : T {
    using typename T::In;
    In f(In);
  };
  template <class U> struct InnerTmpl : U {
    using typename U::In;
    In f(In);
  };
};

template <class T> typename Box<T>::In Box<T>::g(In a) { return a; }
template <class T> typename Box<T>::In Box<T>::g_qual_param(typename Box<T>::In a) { return a; }
template <class T> Box<T>::In Box<T>::g_implicit_typename(In a) { return a; }
template <class U> typename Box<U>::In Box<U>::g_renamed(typename Box<U>::In a) { return a; }
template <class T>
const typename Box<T>::In& Box<T>::ref(const typename Box<T>::In& a) { return a; }
template <class T>
typename Box<T>::In* Box<T>::ptr(typename Box<T>::In* p) { return p; }
template <class T>
Wrap<typename Box<T>::In> Box<T>::wrap(Wrap<typename Box<T>::In> w) { return w; }
template <class T>
typename Box<T>::In (*Box<T>::fp(typename Box<T>::In))(typename Box<T>::In) { return nullptr; }
template <class T>
auto Box<T>::tr(In a) -> typename Box<T>::In { return a; }
template <class T> typename Box<T>::In Box<T>::s{};
template <class T>
template <class U>
typename Box<T>::In Box<T>::tm(typename Box<T>::In a, U) { return a; }
template <class T>
typename Box<T>::In::Sub Box<T>::sub(typename Box<T>::In::Sub a) { return a; }
template <class T>
template <class U>
typename Box<T>::In::template Rebind<U> Box<T>::rb(U) { return {}; }
template <class T>
template <class U>
typename Box<T>::In::template Rebind<U>::type Box<T>::rb_type(U u) { return u; }
template <class T>
typename T::template OuterRebind<typename Box<T>::In> Box<T>::outer_rb(In a) { return {a}; }
template <class T>
int Box<T>::nx() noexcept(Box<T>::In::k == 7) { return 19; }
template <class T>
typename Box<T>::In Box<T>::Inner::f(In a) { return a; }
template <class T>
typename OuterHost<T>::InnerUsing::In OuterHost<T>::InnerUsing::f(In a) { return a; }
template <class T>
template <class U>
typename OuterHost<T>::template InnerTmpl<U>::In OuterHost<T>::InnerTmpl<U>::f(In a) { return a; }

// 2. Partial specialization out-of-line member definition.
template <class T> struct PSpec;
template <class T> struct PSpec<T*> : T {
  using typename T::In;
  In g(In);
};
template <class T> typename PSpec<T*>::In PSpec<T*>::g(typename PSpec<T*>::In a) { return a; }

// 3. Pack form `using typename Ts::In...;` (pack size 1, 2 compatible, 0 uninstantiated).
struct Shared {
  struct Sub { int d = 13; };
  int v = 42;
};
struct A1 { using In = Shared; };
struct A2 { using In = Shared; };

template <class... Ts> struct PBox : Ts... {
  using typename Ts::In...;
  In g(In);
  const In& ref(const In&);
  typename In::Sub sub(typename In::Sub);
  static In s;
  template <class U> In tm(In, U);
};
template <class... Us>
typename PBox<Us...>::In PBox<Us...>::g(typename PBox<Us...>::In a) { return a; }
template <class... Ts>
const typename PBox<Ts...>::In& PBox<Ts...>::ref(const typename PBox<Ts...>::In& a) { return a; }
template <class... Ts>
typename PBox<Ts...>::In::Sub PBox<Ts...>::sub(typename PBox<Ts...>::In::Sub a) { return a; }
template <class... Ts> typename PBox<Ts...>::In PBox<Ts...>::s{};
template <class... Ts>
template <class U>
typename PBox<Ts...>::In PBox<Ts...>::tm(typename PBox<Ts...>::In a, U) { return a; }

template <class... Ts> struct EmptyOk : Ts... {
  using typename Ts::In...;
  int keep = 1;
  int uninst();
};
template <class... Ts>
int EmptyOk<Ts...>::uninst() { return In::k; }

struct AltBase { struct In { int v = 23; }; };
struct AltBase2 { struct In { int v = 29; }; };

int main() {
  Box<Base> b;
  Base::In x;
  auto r1 = b.g(x);
  auto r2 = b.g_qual_param(x);
  auto r3 = b.g_implicit_typename(x);
  auto r4 = b.g_renamed(x);
  auto& r5 = b.ref(x);
  auto* r6 = b.ptr(&x);
  auto r7 = b.wrap({x});
  auto fn = b.fp(x);
  auto r8 = b.tr(x);
  auto r9 = b.sub({});
  auto r10 = b.rb(0);
  auto r11 = b.rb_type(11);
  auto r12 = b.tm(x, 0);
  auto r13 = b.outer_rb(x);
  int r14 = b.nx();
  Box<Base>::Inner in1;
  OuterHost<AltBase>::InnerUsing in2;
  OuterHost<int>::InnerTmpl<AltBase2> in3;
  PSpec<Base*> ps;
  PBox<Base> pb1;
  PBox<A1, A2> pb2;
  EmptyOk<> e0;
  std::printf(
      "%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n",
      r1.v, r2.v, r3.v, r4.v, r5.v, r6->v, r7.x.v, r8.v,
      r9.d, r10.m, r11, fn == nullptr ? 11 : 0, r12.v + 4, r13.x.v,
      r14, in2.f(AltBase::In{}).v, in3.f(AltBase2::In{}).v,
      in1.f(Box<Base>::s).v, ps.g(x).v,
      pb2.g(PBox<A1, A2>::s).v, pb2.ref(PBox<A1, A2>::s).v,
      pb2.sub({}).d, e0.keep, pb1.tm(PBox<Base>::s, 0).v - 5);
  return 0;
}
