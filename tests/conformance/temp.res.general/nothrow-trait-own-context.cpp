// An error in the trait's own substitution context answers the trait, also
// within the computation of an exception specification: the constructor of
// `Z` needs `a`'s initializer, which is not parsed yet where the
// noexcept-specifier of `f` is, so `Z` is not constructible there, and the
// class is a good one afterwards (WP-5832).
//@ std: c++20
//@ expect: compile-ok
struct Q { Q() noexcept {} };
struct O {
  struct Z { Q a{}; };
  template <class T> void f() noexcept(__is_nothrow_constructible(Z));
  int i = 1;
};
extern const int w = noexcept(O().f<int>());
static_assert(w == 0);
O::Z z;
static_assert(__is_nothrow_constructible(O::Z));
