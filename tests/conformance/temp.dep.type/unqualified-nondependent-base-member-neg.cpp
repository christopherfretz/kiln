// [temp.dep.type], [class.member.lookup]: negative controls for WP-4802.
// Explicit `this->field` and `this->f(1)` remain dependent and diagnose
// ambiguity across the dependent base `T`; unqualified `f(1L)` stays bound to
// `Base`'s overloads (diagnosing ambiguity rather than calling `D::f(long)`);
// and non-virtual diamonds diagnose ambiguous derived-to-base conversion.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 25:39 error "member 'field' found in multiple base classes of different types"
//@ diag: 26:36 error "member 'f' found in multiple base classes of different types"
//@ diag: 27:54 error "call to member function 'f' is ambiguous"
//@ diag: 32:36 error "ambiguous conversion from derived class 'Diamond<DiamondD>' to base class 'Base'"
//@ diag: 33:33 error "ambiguous conversion from derived class 'Diamond<DiamondD>' to base class 'Base'"

struct Base {
  int field = 1;
  int f(int) { return 1; }
  int f(double) { return 2; }
};
struct D {
  int field = 5;
  int f(int) { return 5; }
  int f(long) { return 6; }
};
template <class T> struct Small : Base, T {
  int bad_this_field() { return this->field; }
  int bad_this_fn() { return this->f(1); }
  template <class U> int bad_bound_ovl(U x) { return f(x); }
};

struct DiamondD : Base {};
template <class T> struct Diamond : Base, T {
  int bad_diamond_field() { return field; }
  int bad_diamond_fn() { return f(1); }
};

int trigger() {
  Small<D> s;
  Diamond<DiamondD> d;
  return s.bad_this_field() + s.bad_this_fn() + s.bad_bound_ovl(1L) +
         d.bad_diamond_field() + d.bad_diamond_fn();
}
