// A constexpr function specialization that is not dependent but is named in
// an initializer of a template definition: kiln leaves it to the
// instantiation unless the initializer's value is computed at the
// definition. Accepted today; clang rejects each line. `U::v` and `U::w`
// GCC 14.2 and 16.1 reject too (WP-5713); `S::v` and `b` they accept
// (WP-5599).
//@ expect: compile-ok
//@ skip(clang): clang instantiates `bad<1>` at the definition (WP-5713)
//@ std: c++20
template <int N> constexpr bool bad() { static_assert(N == 0); return true; }
template <class T> struct S { static constexpr bool v = bad<1>() && sizeof(T); };
template <class T> int k() { bool b = bad<1>() && sizeof(T); return b; }
template <class T> struct U {
  static constexpr bool v = 1 || bad<1>();
  static inline const bool w = bad<1>();
};
