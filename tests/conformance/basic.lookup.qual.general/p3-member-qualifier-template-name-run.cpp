// [basic.lookup.qual.general]/2: `A` of `t.A::m()`, a class template where the
// expression is, is looked up in the class of the object first: with an object of a
// dependent type that is not the current instantiation, in the instantiation (WP-5817).
// clang 19 and 22 say so; g++ 13, 14 and 16.1 reject every line, as kiln did.
//@ expect: run
//@ stdout: 50 50 50 50 50
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 50; } };
struct X : B2 { using A = B2; };
template <class U> struct Q {};
namespace class_template {
template <class U> struct A;
template <class T> int f(T &t) { return t.A::m(); }
template <class T> struct C { struct H : T {}; int f() { H h; return h.A::m(); } };
template <class T> int g(T &) { struct L : T {} l; return l.A::m(); }
}  // namespace class_template
namespace alias_template {
template <class U> using A = U;
template <class T> int f(T *t) { return t->A::m(); }
}  // namespace alias_template
template <template <class> class A, class T> int parameter(T &t) { return t.A::m(); }
int main() {
  X x;
  printf("%d %d %d %d %d\n", class_template::f(x), class_template::C<X>().f(), class_template::g(x),
         alias_template::f(&x), parameter<Q>(x));
}
