// The written-reference table (spec/ast.md §18.9.1), the qualifier of a member
// access that names nothing at the definition, on an object of the current
// instantiation with a dependent base (WP-5817). The pattern's rows are
// `(dependent)`; each specialization has rows for what its class has: `X1::A`,
// `X1::M`, `Q` and the member. A member that is never instantiated has the pattern's
// rows alone.
//@ args: --target=x86_64-unknown-linux-gnu
//@ written-refs: spec-member-qualifier-dependent-base.refs
struct B1 { int m(); int d; };
struct B2 { int m(); int d; };
struct X1 : B1 { using A = B1; struct M { using Q = B1; }; };
struct X2 : B2 { typedef B2 A; struct M { using Q = B2; }; };
template <class T> struct C : T {
  int by_this() { return this->A::m(); }
  int two(C *p) { return p->M::Q::m(); }
  int data(C &o) { return o.A::d; }
  C *operator->();
  int arrow(C &c) { return c->A::m(); }
  int lambda() { return [this](auto a) { return this->A::m() + a; }(0); }
  int never() { return this->Nowhere::m(); }
};
template <class T> struct P;
template <class T> struct P<T *> : T { int f() { return this->A::m(); } };
int Hidden;
template <class T> int object(T &t) { return t.Hidden::m(); }
struct X3 : B1 { using Hidden = B1; };
int a = C<X1>().by_this() + C<X2>().by_this() + C<X1>().by_this();
int b(C<X1> c, C<X2> d) { return c.two(&c) + d.two(&d) + c.data(c) + c.arrow(c) + c.lambda(); }
int c = P<X1 *>().f();
int d(X3 &x) { return object(x); }
// Before an overloaded member or a member template the qualifier has the pattern's row
// alone; the member has a row for each specialization all the same (WP-6263).
struct O { int o(); int o(int); template <class V> int t(V); };
struct XO : O { using A = O; };
template <class T> struct S : T {
  int over() { return this->A::o(); }
  int deduced() { return this->A::t(0); }
  int written() { return this->A::template t<int>(0); }
};
int e(S<XO> s) { return s.over() + s.deduced() + s.written(); }
