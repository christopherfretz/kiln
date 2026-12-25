// [dcl.struct.bind]/1: `auto [a, b]{x};` with an array prvalue `x` copies the
// elements, so a class that cannot be copied is rejected, as by GCC 14 and
// 16.1; `= x` and `(x)` copy nothing and accept it (WP-6319). clang 22 accepts
// all three.
//@ std: c++17
//@ expect: compile-fail
//@ skip(clang): clang 22 copies nothing, clang 19 rejects the form for every class
//@ strict-diags
//@ diag: 24:8 error "call to deleted constructor of 'Deleted[2]'"
//@ diag: 16:3 note "'Deleted' has been explicitly marked deleted here"
//@ diag: 25:8 error "call to implicitly-deleted copy constructor of 'MoveOnly[2]'"
//@ diag: 21:3 note "copy constructor is implicitly deleted because 'MoveOnly' has a user-declared move constructor"
struct Deleted {
  int v;
  Deleted(int x) : v(x) {}
  Deleted(const Deleted &) = delete;
};
struct MoveOnly {
  int v;
  MoveOnly(int x) : v(x) {}
  MoveOnly(MoveOnly &&o) : v(o.v) {}
};
int f() {
  auto [a, b]{(Deleted[2]){1, 2}};
  auto [c, d]{(MoveOnly[2]){1, 2}};
  auto [e, g] = (Deleted[2]){1, 2};
  auto [h, i]((MoveOnly[2]){1, 2});
  return a.v + b.v + c.v + d.v + e.v + g.v + h.v + i.v;
}
