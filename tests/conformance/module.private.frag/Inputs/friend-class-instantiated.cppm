export module pvfi;

// Every class with a friend is defined in the private module fragment.
struct Any { template <class T> Any(T &) {} };

export template <class T> int call(T &t) { return g(t); }
export template <class T> int outer(T &t) { return call(t); }
export template <class T> int value = g(T::object);
export template <class T> struct Static { static int member; };
template <class T> int Static<T>::member = g(T::object);
export template <class T> struct Member { T *p; int used() { return g(*p); } int unused() { return g(*p); } };
export struct Base { virtual int f() = 0; };
export template <class T> struct Virtual : Base { T *p; Virtual(T *p) : p(p) {} int f() override { return g(*p); } };

// With a second `g` that takes every class: the friend is the better match.
namespace fallback { int g(Any) { return 5; } }
export namespace fallback { template <class T> int call(T &t) { return g(t); } }

export int required_in_the_module(int which);
export Base &make();
export struct E;
export Member<E> &member();

module :private;

struct E { friend int g(E &) { return 1; } static E object; };
E E::object;
template <int> struct Q { friend int g(Q &) { return 1; } static Q object; };
template <int I> Q<I> Q<I>::object;
namespace fallback { struct F { friend int g(F &) { return 1; } }; F f; }

// Explicitly instantiated, and by a vtable alone.
template int call(Q<1> &);
Base &make() { static Virtual<E> v(&E::object); return v; }
Member<E> &member() { static Member<E> m{&E::object}; return m; }

int required_in_the_module(int which) {
  switch (which) {
  case 0: return call(E::object);
  case 1: return outer(Q<2>::object);
  case 2: return value<Q<3>>;
  case 3: return Static<Q<4>>::member;
  case 4: return member().used();
  case 5: return make().f();
  case 6: return fallback::call(fallback::f);
  case 7: return call(Q<1>::object);
  }
  return 0;
}
