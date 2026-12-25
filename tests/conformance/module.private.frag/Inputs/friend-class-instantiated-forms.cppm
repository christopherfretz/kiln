// One template per way to require a definition; the class is in the fragment.
export module pvff;
export template <class T> struct Cmp { T *p; bool operator==(const Cmp &o) const { return *p == *o.p; } };
export template <class T> struct Dflt { T t; bool operator==(const Dflt &) const = default; };
export template <class T> struct Init { T *p; int a = g(*p); int b{g(T::object)}; };
export template <class T> auto deduced(T &t) { return g(t); }
export template <class T> constexpr int cx(T &t) { return g(t); }
export template <class T> int ne(T &t) noexcept(noexcept(g(t))) { return noexcept(g(t)) ? 1 : 0; }
export template <class T> int da(T &t, int x = g(T::object)) { return x; }
export template <class T> int lam(T &t) { return [&](auto &u) { return g(u); }(t); }
export template <class T> struct Conv { operator int() const { return g(T::object); } };
export template <class T> struct Dtor { int *r; ~Dtor() { *r = g(T::object); } };
export template <class T> struct CtorB { int v; CtorB() : v(g(T::object)) {} };
template <class T> struct Derived : CtorB<T> { using CtorB<T>::CtorB; };
template <class T> int stat() { static int s = g(T::object); return s; }
export template <class T> inline int iv = g(T::object);
template <class T> struct Out { template <class U> struct In { int f(); }; };
template <class T> template <class U> int Out<T>::In<U>::f() { return g(T::object); }
export struct E; export int in(int);
module :private;
struct E { int v = 0; friend int g(E &) noexcept { return 1; } static E object;
 friend bool operator==(const E &, const E &) { return true; } };
E E::object;
int in(int w) {
  E &e = E::object; int r = 0;
  switch (w) {
  case 0: return Cmp<E>{&e} == Cmp<E>{&e};
  case 1: return Dflt<E>{} == Dflt<E>{};
  case 2: { Init<E> i{&e}; return i.a * i.b; }
  case 3: return deduced(e);
  case 4: return cx(e);
  case 5: return ne(e);
  case 6: return da(e);
  case 7: return lam(e);
  case 8: return Conv<E>{};
  case 9: { { Dtor<E> d{&r}; } return r; }
  case 10: return Derived<E>{}.v;
  case 11: return stat<E>();
  case 12: return iv<E>;
  case 13: return Out<E>::In<int>{}.f();
  }
  return 0;
}
