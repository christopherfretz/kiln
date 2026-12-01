// [expr.ref]/6.3.2, [expr.cond]: GNU `x ?: y` whose `x` names a non-static
// member function without calling it, in a class template: clang's
// "reference to non-static member function must be called" at the
// definition, and the instantiation rebuilds the erroneous expression from
// its operands (no internal error, nothing reported again). Reduced from GCC
// g++.dg/ext/pr77496.C. WP-3846.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:20 error "reference to non-static member function must be called"
//@ diag: 14:20 error "reference to non-static member function must be called"
template <class T> struct z : T {
  bool zz() { return false; }
  int f() { return zz ?: 1; }
  int g() { return zz ?: zz(); }
  int h(T t) { return t.n ?: 2; }
};
struct t { int n = 0; };
int main() {
  z<t> x;
  return x.f() + x.g() + x.h(t{});
}
