// [dcl.constexpr]/1, [temp.expl.spec] (C++17+, WP-4175):
// From C++17, a `static constexpr` data member is implicitly `inline`, so its
// in-class initializer is deferred until odr-use / constant evaluation. An
// explicit specialization before any use overrides the primary pattern's
// initializer.
//@ expect: run
//@ std: c++17

template <class T> struct A {
  static constexpr int k = 1;
};
template <> constexpr int A<int>::k = 7;

template <class T> struct B {
  static constexpr int k = 2;
};
template <> const int B<int>::k = 8;

static_assert(A<int>::k == 7);
static_assert(A<char>::k == 1);

int main() {
  if (A<int>::k != 7) return 1;
  if (A<char>::k != 1) return 2;
  if (B<int>::k != 8) return 3;
  if (B<char>::k != 2) return 4;
  return 0;
}
