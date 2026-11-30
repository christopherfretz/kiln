// In C++98, class-type contextual implicit conversion does not apply to array
// declarator bounds or integral constant expression sites (bit-field widths,
// enumerators, case labels, _BitInt widths); switch and new first-bound
// conversions remain allowed ([stmt.switch]/2, [expr.new]/6).
//@ std: c++98
//@ expect: compile-fail
//@ strict-diags
//@ diag: 18:7 error "size of array has non-integer type 'CI'"
//@ diag: 20:9 error "size of array has non-integer type 'CI'"
//@ diag: 21:23 error "integral constant expression must have integral or unscoped enumeration type, not 'CI'"
//@ diag: 22:16 error "integral constant expression must have integral or unscoped enumeration type, not 'CI'"
//@ diag: 23:22 error "integral constant expression must have integral or unscoped enumeration type, not 'CI'"
//@ diag: 24:11 error "integral constant expression must have integral or unscoped enumeration type, not 'CI'"
struct CI { operator int() const { return 4; } };
CI ci;

// File-scope and block-scope array bounds: non-integer error (no VLA).
int g[ci];
void f() {
  int a[ci];
  struct BF { int b : ci; };
  enum E { e = ci };
  switch (ci) { case ci: break; }
  _BitInt(ci) bi;
  int *p = new int[ci];
  delete[] p;
}
