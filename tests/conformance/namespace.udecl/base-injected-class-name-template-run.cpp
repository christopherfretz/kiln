// [class.member.lookup], [class.pre]/2, [temp.dep.type], [namespace.udecl]/1:
// in a class template, `using M::B;` with a non-dependent base `M` beside a
// dependent one names `B`'s injected-class-name at the definition; `using
// typename T::B;` through a dependent base names it at instantiation; and a
// class template base's own injected-class-name is found through a
// non-template class derived from a specialization of it.
//@ expect: run
//@ stdout: 3 4 1
extern "C" int printf(const char *, ...);
struct B {
  int member = 3;
};
struct M : B {};
struct Q {};
template <class T> struct E : M, T {
  using M::B;
  B *p = nullptr;
  int f() { return B{}.member; }
};
template <class T> struct F : T {
  using typename T::B;
  B b;
  int f() { return b.member + 1; }
};
template <class Derived, class T> struct TO {
  int to() { return 1; }
};
struct Mid : TO<Mid, int> {};
template <class T> struct G : Mid {
  using Mid::TO;
  int g() { return TO::to(); }
};
int main() {
  E<Q> e;
  F<M> f;
  G<int> g;
  printf("%d %d %d\n", e.f(), f.f(), g.g());
  return e.p == nullptr ? 0 : 1;
}
