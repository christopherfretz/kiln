// [basic.lookup.qual.general]/2, [over.ref]/1: `A` of `c->A::m()`, with the class's own
// `operator->`, is looked up in the class of what the operator returns, which the
// definition does not know, also when the class has no dependent base (WP-5817).
// g++ 13, 14 and 16.1 and kiln.
//@ expect: run
//@ skip(clang): clang 19 and 22 look at the class of `c` alone: "use of undeclared identifier 'A'"
//@ stdout: 2 2
extern "C" int printf(const char *, ...);
struct B { int m() { return 2; } };
struct X : B { using A = B; };
X x;
template <class T> struct Other { X *operator->() { return &x; } int f(Other &c) { return c->A::m(); } };
template <class T> struct Dependent { T *operator->() { return &x; } int f() { return (*this)->A::m(); } };
template <class T> struct Never { Never *operator->() { return this; } int f(Never &c) { return c->A::m(); } };
template struct Other<int>;
int main() {
  Other<int> c;
  Never<int> never;
  (void)never;
  printf("%d %d\n", c.f(c), Dependent<X>().f());
}
