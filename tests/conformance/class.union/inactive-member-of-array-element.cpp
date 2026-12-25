// [class.union.general]/6, [expr.const]/10.9: the inactive member of a union in
// an array object is not read, in the first, a middle and the last element, of
// an array of arrays and of one on the heap too (WP-5906).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 65:15 error "constexpr variable 'first' must be initialized by a constant expression"
//@ diag: 44:10 note "read of member 'i' of union with active member 'c' is not allowed in a constant expression"
//@ diag: 65:23 note "in call to 'read(0)'"
//@ diag: 66:15 error "constexpr variable 'middle' must be initialized by a constant expression"
//@ diag: 44:10 note "read of member 'i' of union with active member 'c' is not allowed in a constant expression"
//@ diag: 66:24 note "in call to 'read(1)'"
//@ diag: 67:15 error "constexpr variable 'last' must be initialized by a constant expression"
//@ diag: 44:10 note "read of member 'i' of union with active member 'c' is not allowed in a constant expression"
//@ diag: 67:22 note "in call to 'read(2)'"
//@ diag: 68:15 error "constexpr variable 'first_row' must be initialized by a constant expression"
//@ diag: 50:6 note "assignment to member 'i' of union with active member 'c' is not allowed in a constant expression"
//@ diag: 68:27 note "in call to 'write(0)'"
//@ diag: 69:15 error "constexpr variable 'last_row' must be initialized by a constant expression"
//@ diag: 50:6 note "assignment to member 'i' of union with active member 'c' is not allowed in a constant expression"
//@ diag: 69:26 note "in call to 'write(1)'"
//@ diag: 70:15 error "constexpr variable 'element' must be initialized by a constant expression"
//@ diag: 56:10 note "read of member 'i' of union with active member 'c' is not allowed in a constant expression"
//@ diag: 70:25 note "in call to 'in_class(1)'"
//@ diag: 71:15 error "constexpr variable 'allocated' must be initialized by a constant expression"
//@ diag: 61:11 note "read of member 'i' of union with active member 'c' is not allowed in a constant expression"
//@ diag: 71:27 note "in call to 'on_heap(2)'"
//@ diag: 73:16 error "constexpr variable 'constant' must be initialized by a constant expression"
//@ diag: 73:27 note "read of member 'c' of union with active member 'i' is not allowed in a constant expression"
union U {
  int i;
  char c;
};
struct S {
  int before;
  U u[2];
  int after;
};

constexpr int read(int n) {
  U a[3] = {{1}, {2}, {3}};
  int *p = &a[n].i;
  a[n].c = 'x';
  return *p;
}
constexpr int write(int n) {
  U a[2][2] = {};
  int *p = &a[n][1].i;
  a[n][1].c = 'x';
  *p = 3;
  return 0;
}
constexpr int in_class(int n) {
  S a[2] = {};
  a[1].u[n].c = 'x';
  return a[1].u[n].i;
}
constexpr int on_heap(int n) {
  U *p = new U[3]{};
  p[n].c = 'x';
  int r = p[n].i;
  delete[] p;
  return r;
}
constexpr int first = read(0);
constexpr int middle = read(1);
constexpr int last = read(2);
constexpr int first_row = write(0);
constexpr int last_row = write(1);
constexpr int element = in_class(1);
constexpr int allocated = on_heap(2);
constexpr U table[2] = {{1}, {2}};
constexpr char constant = table[1].c;
