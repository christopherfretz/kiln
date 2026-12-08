// [namespace.std]/6: taking the address of any of the seven non-addressable
// standard library builtin functions is ill-formed in C++20+.
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:14 error "taking address of non-addressable standard library function"
//@ diag: 28:14 error "taking address of non-addressable standard library function"
//@ diag: 29:11 error "taking address of non-addressable standard library function"
//@ diag: 30:12 error "taking address of non-addressable standard library function"
//@ diag: 31:11 error "taking address of non-addressable standard library function"
//@ diag: 32:25 error "taking address of non-addressable standard library function"
//@ diag: 33:26 error "taking address of non-addressable standard library function"
//@ diag: 34:14 error "taking address of non-addressable standard library function"
//@ diag: 35:30 error "taking address of non-addressable standard library function"
//@ diag: 36:24 error "taking address of non-addressable standard library function"
//@ diag: 37:15 error "taking address of non-addressable standard library function"
//@ diag: 38:15 error "taking address of non-addressable standard library function"
//@ diag: 39:25 error "taking address of non-addressable standard library function"
//@ diag: 40:24 error "taking address of non-addressable standard library function"
//@ diag: 41:24 error "taking address of non-addressable standard library function"
//@ diag: 42:33 error "taking address of non-addressable standard library function"
//@ diag: 43:29 error "taking address of non-addressable standard library function"
#include <memory>
#include <utility>

int test(int v) {
  auto p1 = &std::move<int&>;
  auto p2 = &(std::move<int&>);
  (void)(&std::move<int&>)(v);
  (void)(*&std::move<int&>)(v);
  (void)(*std::move<int&>)(v);
  int&& (*pf1)(int&) = &std::forward<int>;
  int&& (*pf2)(int&&) = &std::forward<int>;
  auto p3 = &std::move_if_noexcept<int>;
  const int& (*pac)(int&) = &std::as_const<int>;
  int* (*pa1)(int&) = &std::addressof<int>;
  auto pa2 = &std::__addressof<int>;
  auto pfl = &std::forward_like<int, int&>;
  int&& (*po1)(int&) = &std::move;
  int&& (*po2)(int&) = std::move;
  int&& (&ro1)(int&) = std::move;
  { using std::move; auto pu = &move<int&>; (void)pu; }
  auto pad = std::addressof(std::move<int&>);
  (void)p1; (void)p2; (void)pf1; (void)pf2; (void)p3; (void)pac; (void)pa1;
  (void)pa2; (void)pfl; (void)po1; (void)po2; (void)ro1; (void)pad;
  return v;
}
