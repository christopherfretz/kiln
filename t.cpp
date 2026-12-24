#include <meta>
struct S {};
template <class T> struct C {
  using NT = S;                       // does not depend on T
  using DT = T;
  template <class U> using AT = U;
  static consteval std::meta::info nt() { return ^^NT; }
  static consteval std::meta::info dt() { return ^^DT; }
  static consteval std::meta::info at() { return ^^AT; }
};
#ifndef N
#define N 0
#endif
#if N == 0
static_assert(C<S>::dt() == ^^C<S>::DT);
#elif N == 1
static_assert(C<S>::nt() == ^^C<S>::NT);
#elif N == 2
static_assert(std::meta::parent_of(C<S>::nt()) == ^^C<S>);
#elif N == 3
static_assert(C<S>::nt() != C<int>::nt());
#elif N == 4
static_assert(C<S>::at() == ^^C<S>::AT);
#elif N == 5
static_assert(std::meta::parent_of(^^C<S>::NT) == ^^C<S>);
#elif N == 6
static_assert(^^C<int>::NT != ^^C<S>::NT);
#endif
int main() {}
