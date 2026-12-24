// [expr.new]/9, [temp.inst]/4, docs/status/deviations.md (WP-6073): inside
// another default argument or default member initializer the place of the
// use is not known yet, so the default constructor is instantiated though
// the list has a value for each element. clang and GCC accept this file.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang accepts it
//@ diag: 12:27 error "static assertion failed due to requirement 'sizeof(int) < 0': never"
constexpr int line(int l = __builtin_LINE()) { return l; }
struct Never {
  template <class T = int>
  Never() { static_assert(sizeof(T) < 0, "never"); }
  Never(int) {}
};
Never *never(Never *p = new Never[line() < 100 ? 2 : 2]{1, 2}) { return p; }
struct Outer { Never *p = never(); };
Outer outer{};
