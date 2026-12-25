// [temp.dep.type]/5.4: the members that a name of the dependent base's class names in
// the instantiation, in the types of the signatures and in the code, for aarch64
// (WP-5817).
//@ expect: ir
//@ std: c++20
//@ args: --target=aarch64-linux-gnu
struct Other { signed char m(); long double d; };
struct X : Other { using A = Other; struct M { using Q = Other; }; };
template <class T> struct C : T {
  auto call() -> decltype(this->A::m()) { return this->A::m(); }
  auto data(C *p) -> decltype(p->M::Q::d) { return p->M::Q::d; }
  template <class U> auto chain(U, C &c) -> decltype(c.A::m()) { return c.A::m(); }
  C *operator->();
  int arrow(C &c) { return c->A::m(); }
};
void use(C<X> &c) {
  c.call();
  c.data(&c);
  c.chain(1, c);
  c.arrow(c);
}
