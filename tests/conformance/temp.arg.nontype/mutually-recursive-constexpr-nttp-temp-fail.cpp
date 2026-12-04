// [temp.arg.nontype]/6, [expr.const]: pointers to actual temporaries and
// automatic variables remain rejected after fixing forward-declared mutually
// recursive `constexpr` variables (WP-4294).
//@ expect: compile-fail
//@ std: c++20
//@ oracle: gcc
//@ diag: 19:22 error "constexpr variable 'p1' must be initialized by a constant expression"
//@ diag: 21:4 error "pointer to temporary object is not allowed in a template argument"
//@ diag: 24:3 error "pointer to temporary object is not allowed in a template argument"
//@ diag: 25:13 error "constexpr variable 'bad' must be initialized by a constant expression"
//@ diag: 29:5 error "non-type template argument is not a constant expression"

struct N {
  const N *p;
};
template <N x> struct A {};
template <const int *p> struct PI {};

constexpr const int *p1 = &(const int &)1;
constexpr const int &r1 = 1;
PI<&r1> pi1;

constexpr const N &r_n = N{nullptr};
A<N{&r_n}> a_temp;
constexpr N bad{&(const N &)N{nullptr}};

void f() {
  constexpr N local{nullptr};
  A<N{&local}> a_local;
}
