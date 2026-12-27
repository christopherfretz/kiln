// [dcl.type.elab]/3, [temp.inst]: the instantiation of a local enumeration, a
// class and variables whose declarations also first declare a class
// (WP-5596). The positive side of
// dependent-definition-with-elaborated-class.cpp.
//@ std: c++20
//@ expect: run
//@ exit: 0
template<class T> int f(T t) {
  enum E : decltype(sizeof(struct Q *)) { zero, one };
  E e = E(t);
  return sizeof e == sizeof(sizeof(int)) && e == one;
}
template<class T> int g(T t) {
  struct alignas(sizeof(struct Q *)) K { T v; } k{t};
  return k.v == t && alignof(K) == sizeof(void *);
}
template<class T> int h(T t) {
  struct Q *p = nullptr;
  int n = sizeof(struct R *), m = t;
  struct Q { T v; } q{t};
  p = &q;
  return p->v == t && n == sizeof(void *) && m == 1;
}
int main() { return f(1) && g(1) && h(1) ? 0 : 1; }
