// [namespace.std]/6: before C++20, taking the address of a non-addressable
// standard library function emits a -Wc++20-compat warning and succeeds.
//@ std: c++17
//@ expect: compile-ok
//@ strict-diags
//@ diag: 13:14 warning "taking address of non-addressable standard library function is incompatible with C++20"
//@ diag: 14:13 warning "taking address of non-addressable standard library function is incompatible with C++20"
//@ diag: 15:14 warning "taking address of non-addressable standard library function is incompatible with C++20"
//@ diag: 16:13 warning "taking address of non-addressable standard library function is incompatible with C++20"
#include <utility>

int f(int v) {
  auto p1 = &std::move<int&>;
  auto p2 = std::move<int&>;
  auto& r1 = std::move<int&>;
  int r = (&std::move<int&>)(v);
  (void)p1; (void)p2; (void)r1;
  return r;
}
