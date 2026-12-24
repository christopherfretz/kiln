// A braced list as the argument of a member call in a class template, with
// the default argument added after the template (ill-formed, no diagnostic
// required, [temp.res.general]/2). Neither name nor argument is dependent, so
// the call uses the declarations before the template: only the variadic
// function is viable, and it cannot take a list. clang 22, 19 and GCC 13, 14,
// 16.1 reject both calls (WP-5941).
//@ expect: compile-fail
//@ diag: 17:32 error "cannot pass initializer list to variadic method"
//@ diag: 18:30 error "cannot pass initializer list to variadic method"
//@ std: c++20
// clang-format off
struct L { int a, b; };
struct Any { Any(...) {} template <class U> Any(U &&) {} };
struct J { int j(Any, int, int = 7, int = 7); int j(...); int j(L, int, int); };
template <class T> struct X : J {
  using J::j;
  int empty() { return this->j({}); }
  int two() { return this->j({1, 2}); }
};
int J::j(Any, int b = 5, int, int) { return b; }
template struct X<int>;
