// [expr.prim.id.dtor]/2: a destructor named through a name that only the dependent
// base's class has. clang 19 and 22 reject the first two at the definition, where `A`
// names no type, and the third in the instantiation (clang 19 with "use of undeclared
// identifier 'M'"); g++ 13, 14 and 16.1 accept all of them (WP-5817).
//@ expect: compile-fail
//@ diag: 13 error "'A' does not refer to a type name in pseudo-destructor expression; expected the name of type 'C<T>'"
//@ diag: 14 error "'A' does not refer to a type name in pseudo-destructor expression; expected the name of type 'C<T>'"
//@ diag: 15 error "M'"
struct B2 {};
struct X : B2 { using A = B2; struct M { using Q = B2; }; };
template <class T> struct C : T {
  void ok(C *p) { p->~C(); p->C::~C(); p->T::~T(); }
  void one(C *p) { p->A::~A(); }
  void two(C *p) { p->A::~B2(); }
  void three(C *p) { p->M::Q::~B2(); }
};
void use(C<X> &c) { c.ok(&c); c.three(&c); }
