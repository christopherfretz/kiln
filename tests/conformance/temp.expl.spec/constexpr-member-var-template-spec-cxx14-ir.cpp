// [dcl.constexpr]/1 (C++14): before C++17, `constexpr` did not make a static
// data member implicitly `inline`, so out-of-class `constexpr` static member
// variable-template explicit specializations (and static data member explicit
// specializations) remain strong external definitions without COMDAT (WP-4071).
//@ expect: ir
//@ std: c++14

template <class T> struct O {
  template <class U> static constexpr int v = 1;
};
template <> template <> constexpr int O<char>::v<long> = 32;

struct S {
  template <class U> static constexpr int v = 1;
};
template <> constexpr int S::v<long> = 33;

template <class T> struct M {
  static const int s;
};
template <> constexpr int M<char>::s = 34;

template <class T> constexpr int g = 1;
template <> constexpr int g<int> = 35;

const int *use() {
  static const int *ps[] = {&O<char>::v<long>, &S::v<long>, &M<char>::s, &g<int>};
  return ps[0];
}
