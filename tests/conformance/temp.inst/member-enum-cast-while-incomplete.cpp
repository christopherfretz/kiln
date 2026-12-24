// [expr.static.cast]/10, [dcl.enum]/6: limit WP-5954. Inside the list of an
// unscoped enumeration without a fixed underlying type the enumeration is
// incomplete, so a cast to it is ill-formed; clang and GCC reject each of
// these. kiln accepts them, in an instantiation as outside a template.
//@ std: c++20
//@ skip(clang): clang rejects a cast to an incomplete enumeration (WP-5954)
//@ skip(gcc): GCC rejects a cast to an incomplete enumeration (WP-5954)
//@ expect: compile-ok
template <class T> struct A {
  enum M { X = 1, Fn = int(M(5)), Cast = int(static_cast<M>(6)), CStyle = int((M)7) };
};
static_assert(A<int>::Fn == 5 && A<int>::Cast == 6 && A<int>::CStyle == 7);
template <class T> constexpr int f() {
  enum M { X = 1, Fn = int(M(5)) };
  return Fn;
}
static_assert(f<int>() == 5);
struct Plain { enum M { X = 1, Fn = int(M(5)) }; };
static_assert(Plain::Fn == 5);
