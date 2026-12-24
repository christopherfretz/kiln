// [basic.lookup.qual.general]/2: `A` of `t.A::m()`, a class template where the
// expression is, is looked up in the class of the object first: with an object of a
// dependent type that is not the current instantiation, in the instantiation (WP-5817).
// clang 19 and 22 say so; g++ 13, 14 and 16.1 reject every line, as kiln did.
//@ expect: run
//@ stdout: 50 50 50 50 50
//@ stdout: 51 52 53
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 50; } };
struct B3 { int n(int i) { return 50 + i; } };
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
// Such an access inside one through the class's own `operator->`, where a template found
// would be the end: in an argument, in a lambda and in a template argument.
namespace inside_own_arrow {
template <class U> struct A;
template <int I> using I2 = B3;
struct Y : B3, X { using Z = B3; };
template <class T> struct C : T {
  C *operator->() { return this; }
  int argument(C &c, T &t) { return c->Z::n(t.A::m() - 49); }
  int lambda(C &c, T &t) { return c->Z::n([&](auto i) { return t.A::m() - i; }(48)); }
  int template_argument(C &c, T &t) { return c->template I2<sizeof(t.A::m())>::n(3); }
};
}  // namespace inside_own_arrow
int main() {
  X x;
  printf("%d %d %d %d %d\n", class_template::f(x), class_template::C<X>().f(), class_template::g(x),
         alias_template::f(&x), parameter<Q>(x));
  inside_own_arrow::C<inside_own_arrow::Y> c;
  printf("%d %d %d\n", c.argument(c, c), c.lambda(c, c), c.template_argument(c, c));
}
