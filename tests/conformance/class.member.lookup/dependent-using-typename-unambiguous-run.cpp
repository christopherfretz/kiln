// [namespace.udecl], [class.member.lookup]: positive controls for dependent
// using-declarations that are NOT ambiguous at template definition time:
// - a single pack-expanded `using typename Ts::In...;`,
// - a derived class template `using typename U::In;` hiding a base class
//   template's `using typename T::In;`,
// - two non-type `using T::f; using U::f;` forming an overload set,
// - `using typename T::In; using U::In;` used as a nested-name-specifier
//   (`In::Sub`, `NnsOnly<T, U>::In::Sub`, where `[basic.lookup.qual]/1`
//   ignores the non-type declaration),
// - `typename AmbigBox<T, U>::In` outside `AmbigBox` (not the current
//   instantiation).
//@ expect: run
//@ std: c++20

struct BaseA {
  struct In {
    int v;
    struct Sub { int w; };
    template <class X> struct Rebind { X x; };
  };
  int f(int a) const { return a + 10; }
};

struct BaseB {
  struct In {
    int v;
    struct Sub { int w; };
  };
  int f(double) const { return 20; }
};

struct NonTypeB {
  static constexpr int In = 7;
};

template <class... Ts>
struct Pack : Ts... {
  using typename Ts::In...;
  In g(In);
  In m;
  typename Pack<Ts...>::In m2;
  typename In::Sub m3;
  typename In::template Rebind<int> m4;
};

template <class... Ts>
typename Pack<Ts...>::In Pack<Ts...>::g(In a) { return a; }

template <class T>
struct Base : T {
  using typename T::In;
};

template <class T, class U>
struct Derived : Base<T>, U {
  using typename U::In;
  In g(In);
};

template <class T, class U>
typename Derived<T, U>::In Derived<T, U>::g(In a) { return a; }

template <class T, class U>
struct OverloadBox : T, U {
  using T::f;
  using U::f;
  int call_int(int a) const { return f(a); }
  int call_double(double d) const { return f(d); }
};

template <class T, class U>
struct NnsOnly : T, U {
  using typename T::In;
  using U::In;
  typename In::Sub a;
  typename NnsOnly<T, U>::In::Sub b;
};

template <class T, class U>
struct AmbigBox : T, U {
  using typename T::In;
  using typename U::In;
};

template <class T, class U>
void free_fn(typename AmbigBox<T, U>::In);

int main() {
  Pack<BaseA> p{{}, {1}, {2}, {3}, {4}};
  if (p.g(BaseA::In{5}).v != 5) return 1;
  if (p.m.v + p.m2.v + p.m3.w + p.m4.x != 10) return 2;

  Derived<BaseA, BaseB> d;
  if (d.g(BaseB::In{9}).v != 9) return 3;

  OverloadBox<BaseA, BaseB> ob;
  if (ob.call_int(5) != 15) return 4;
  if (ob.call_double(1.0) != 20) return 5;

  NnsOnly<BaseA, NonTypeB> nns{{}, {}, {11}, {13}};
  if (nns.a.w + nns.b.w != 24) return 6;
  return 0;
}
