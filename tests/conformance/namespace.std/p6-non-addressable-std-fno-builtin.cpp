// [namespace.std]/6: -fno-builtin-std-move disables non-addressable recognition
// of std::move while leaving other std builtins checked.
//@ std: c++20
//@ args: -fno-builtin-std-move
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:14 error "taking address of non-addressable standard library function"
#include <utility>

void f() {
  auto p1 = &std::move<int&>;
  auto p2 = &std::move_if_noexcept<int>;
  (void)p1; (void)p2;
}
