// [expr.new]/23, [temp.dep.expr]/3 (WP-3902): ill-formed non-dependent
// initializers and incomplete allocated types in a template placement-new are
// diagnosed in the template pattern, matching clang.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 16:24 error "no matching constructor for initialization of 'X'"
//@ diag: 17:24 error "no matching constructor for initialization of 'X'"
//@ diag: 18:24 error "allocation of incomplete type 'Inc'"
inline void *operator new(__SIZE_TYPE__, void *p) noexcept { return p; }
struct X {
  int v;
  X(int x) : v(x) {}
};
struct Inc;
template <class P> void bad_placement_new(P buf) {
  auto *p1 = new (buf) X("bad");
  auto *p2 = new (buf) X{1, 2};
  auto *p3 = new (buf) Inc;
}
