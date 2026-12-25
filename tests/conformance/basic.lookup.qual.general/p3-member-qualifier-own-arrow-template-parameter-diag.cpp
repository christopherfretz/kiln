// [basic.lookup.qual.general]/2: `A` of `c->A::m()` names a template template parameter, and
// `c` is of the class itself with an own `operator->`: the search ends at the parameter,
// although the class of the object has an `A` too. kiln gives the error in the
// instantiation, as for `this->A::m()`; clang 19 and 22 and g++ at the definition (WP-5817).
//@ expect: compile-fail
//@ skip(clang): another text
//@ diag: 16 error "cannot be used prior to '::' because it has no members"
//@ diag: 17 error "cannot be used prior to '::' because it has no members"
//@ diag: 18 error "cannot be used prior to '::' because it has no members"
struct B2 { int m() { return 2; } };
struct X : B2 { using A = B2; };
template <class U> struct Id {};
template <class T, template <class> class A> struct C : T {
  C *operator->() { return this; }
  C &r = *this;
  int f(C &c) { return c->A::m(); }
  int g() { return this->r->A::m(); }
  int h() { return r->A::m(); }
};
int main() {
  C<X, Id> c;
  return c.f(c) + c.g() + c.h();
}
