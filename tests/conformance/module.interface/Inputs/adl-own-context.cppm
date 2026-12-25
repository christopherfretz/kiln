export module aoc;
import aocm;

struct Any { int *p; template <class T> Any(T &t) : p(&t.v) {} };
int g(Any) { return 1; }
int operator+(Any, int) { return 1; }
void swap(Any a, Any) { *a.p = 1; }

export template <class T> struct Virtual {
  T *p;
  Virtual(T *p) : p(p) {}
  virtual int f() { return g(*p); }
  virtual ~Virtual() {}
};
export template <class T> int call(T &t) { return g(t); }
export template <class T> int add(T &t) { return t + 1; }
export template <class T> int swapped(T &t) { swap(t, t); return t.v; }
export template <class T> int nested(T &t) { return [](auto &u) { return g(u); }(t); }
export template <class T> int by_vtable(T &t) {
  Virtual<T> v(&t);
  Virtual<T> *volatile p = &v;
  return p->f();
}

export struct E { int v = 0; };
export struct Other { int v = 0; };
export inline bool in() {
  E e;
  // The `g` for this one is in a module that `aoc` does not import itself.
  auto b = base();
  return call(b) == 2 && call(e) == 1 && add(e) == 1 && swapped(e) == 1 &&
         nested(e) == 1 && by_vtable(e) == 1;
}
