// [namespace.std]/6: non-call contexts (decay, casts, reference binding,
// comma, conditional, unevaluated operands, NTTPs) reject non-addressable std
// functions in C++20+.
//@ std: c++23
//@ args: -ferror-limit=0
//@ expect: compile-fail
//@ strict-diags
//@ diag: 42:12 error "taking address of non-addressable standard library function"
//@ diag: 43:14 error "taking address of non-addressable standard library function"
//@ diag: 44:13 error "taking address of non-addressable standard library function"
//@ diag: 45:42 error "taking address of non-addressable standard library function"
//@ diag: 46:44 error "taking address of non-addressable standard library function"
//@ diag: 47:30 error "taking address of non-addressable standard library function"
//@ diag: 48:14 error "taking address of non-addressable standard library function"
//@ diag: 49:15 error "taking address of non-addressable standard library function"
//@ diag: 50:12 error "taking address of non-addressable standard library function"
//@ diag: 51:25 error "taking address of non-addressable standard library function"
//@ diag: 52:14 error "taking address of non-addressable standard library function"
//@ diag: 53:9 error "taking address of non-addressable standard library function"
//@ diag: 54:10 error "taking address of non-addressable standard library function"
//@ diag: 55:24 error "taking address of non-addressable standard library function"
//@ diag: 56:24 error "taking address of non-addressable standard library function"
//@ diag: 57:31 error "taking address of non-addressable standard library function"
//@ diag: 58:33 error "taking address of non-addressable standard library function"
//@ diag: 59:6 error "taking address of non-addressable standard library function"
//@ diag: 60:5 error "taking address of non-addressable standard library function"
//@ diag: 61:6 error "taking address of non-addressable standard library function"
//@ diag: 62:5 error "taking address of non-addressable standard library function"
//@ diag: 63:5 error "taking address of non-addressable standard library function"
#include <utility>

void take_ptr(int&& (*)(int&));
void take_ref(int&& (&)(int&));
void side_effect();
int&& helper(int& v);

template <auto F> struct Y {};
template <int&& (*F)(int&)> struct Z {};
template <int&& (&F)(int&)> struct W {};

int test(int v, bool b) {
  take_ptr(std::move<int&>);
  auto pp = +std::move<int&>;
  auto pd = std::move<int&>;
  auto ps = static_cast<int&& (*)(int&)>(std::move<int&>);
  auto&& rs = static_cast<int&& (&)(int&)>(std::move);
  auto pc = (int&& (*)(int&))std::move<int&>;
  auto& r1 = std::move<int&>;
  auto&& r2 = std::move<int&>;
  take_ref(std::move<int&>);
  (void)(side_effect(), std::move<int&>)(v);
  (void)(b ? std::move<int&> : helper)(v);
  (void)std::move<int&>;
  (void)&std::move<int&>;
  using T1 = decltype(&std::move<int&>);
  using T2 = decltype((std::move<int&>));
  constexpr auto sz = sizeof(&std::move<int&>);
  constexpr bool ne = noexcept(&std::move<int&>);
  Y<&std::move<int&>> y1;
  Y<std::move<int&>> y2;
  Z<&std::move> z1;
  Z<std::move> z2;
  W<std::move> w1;
  (void)pp; (void)pd; (void)ps; (void)rs; (void)pc; (void)r1; (void)r2;
  (void)sz; (void)ne; (void)y1; (void)y2; (void)z1; (void)z2; (void)w1;
  return v;
}
