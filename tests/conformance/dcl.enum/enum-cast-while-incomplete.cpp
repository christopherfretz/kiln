// [expr.static.cast]/10, [dcl.enum]/6: limit WP-5954. Inside the list of an
// unscoped enumeration without a fixed underlying type the enumeration is
// incomplete, so a cast to it is ill-formed; clang and GCC reject each of
// these. kiln accepts them outside a template. In an instantiation it
// rejects them (`temp.inst/enum-cast-in-its-own-list.cpp`).
//@ std: c++20
//@ skip(clang): clang rejects a cast to an incomplete enumeration (WP-5954)
//@ skip(gcc): GCC rejects a cast to an incomplete enumeration (WP-5954)
//@ expect: compile-ok
struct Plain {
  enum M { X = 1, Fn = int(M(5)), Cast = int(static_cast<M>(6)), CStyle = int((M)7) };
};
static_assert(Plain::Fn == 5 && Plain::Cast == 6 && Plain::CStyle == 7);
constexpr int f() {
  enum M { X = 1, Fn = int(M(5)) };
  return Fn;
}
static_assert(f() == 5);
