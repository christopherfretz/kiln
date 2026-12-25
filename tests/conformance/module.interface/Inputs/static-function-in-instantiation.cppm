export module sfi;

template <class T> int call(T &t) { return g(t); }
template <class T> int outer(T &t) { return call(t); }
template <class T> int value = g(T::object);
export struct E { int v = 0; static E object; };
E E::object;
export int in(int);

static int g(E &) { return 1; }
namespace { struct F { static F object; }; F F::object; int g(F &) { return 1; } }

int in(int which) {
  switch (which) {
  case 0: return call(E::object);
  case 1: return outer(F::object);
  case 2: return value<E>;
  }
  return 0;
}
