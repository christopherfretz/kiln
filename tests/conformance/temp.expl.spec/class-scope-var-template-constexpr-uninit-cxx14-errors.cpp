// [dcl.constexpr]/1, [class.static.data]/3 (C++14, CWG 727, WP-4175):
// Before C++17, an uninitialized in-class explicit specialization of a
// `constexpr` static member variable template is ill-formed (both non-inline
// `constexpr` and explicit `inline constexpr`).
//@ expect: compile-fail
//@ std: c++14

struct S {
  template <class T> static constexpr int v = 1;
  template <> constexpr int v<int>;
  template <> static constexpr int v<long>;
  template <> inline constexpr int v<short>;
};
