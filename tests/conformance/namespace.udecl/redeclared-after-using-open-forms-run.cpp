// Open (WP-6341): calls of a dependent member name ([temp.dep.type]/5) in a
// form kiln does not look up at the instantiation. They keep the declaration
// the using-declaration named and do not use the default argument added
// after the template, as in clang 22 and 19. GCC 13, 14 and 16.1 use it and
// give 5. In `argument` only the argument is type-dependent (ill-formed, no
// diagnostic required, [temp.res.general]/2). `t.m(0)` through the parameter
// itself gives 5 in kiln too (WP-5941 pins the open forms).
//@ expect: run
//@ std: c++20
//@ stdout: 2 2 2 2 2 2 2 5
//@ skip(clang): clang does not see the default argument in the last call
// clang-format off
extern "C" int printf(const char *, ...);
struct B {
  int m(int, int);
  int m(long);
  static int s(int, int);
  static int s(long);
};
struct D : B {
  using B::m;
  using B::s;
};
struct Holder {
  typedef D type;
  D d;
};
template <class T> int placeholder(T t) { auto d = t; return d.m(0); }
template <class T> int placeholder_ref(T t) { auto &d = t; return d.m(0); }
template <class T> int decltype_of(T t) { decltype(t) d; return d.m(0); }
template <class T> int member(T t) { auto d = t.d; return d.m(0); }
template <class T> int qualifier(T t) { return decltype(t)::s(0); }
template <class T> int nested_name(T) { return T::type::s(0); }
template <class T> struct Around {
  int k() { return 0; }
  int argument() { D d; return d.m(k()); }
};
template <class T> int parameter(T t) { return t.m(0); }
int B::m(int, int b = 5) { return b; }
int B::m(long) { return 2; }
int B::s(int, int b = 5) { return b; }
int B::s(long) { return 2; }

int main() {
  printf("%d %d %d %d %d %d %d %d\n", placeholder(D()), placeholder_ref(D()),
         decltype_of(D()), member(Holder()), qualifier(D()),
         nested_name(Holder()), Around<int>().argument(), parameter(D()));
}
