// A private constructor selected in the body of a lambda in a member function's
// constraint. The body is not in the constraint's immediate context: the program
// is ill-formed for R<long>, and clang and g++ report the constructor. kiln
// accepts it and calls g(int) (WP-6417); it must not call g(...) silently.
//@ expect: compile-ok
//@ skip(clang): clang rejects the constructor in the lambda's body
//@ std: c++20

template <class Z> struct R;
class C {
  constexpr C(int) {}
  friend struct R<int>;

public:
  C();
};
template <class Z> struct R {
  static int g(int) requires ([] { return sizeof(C(1)); }() > 0);
  static char g(...);
};
static_assert(sizeof(R<int>::g(1)) == sizeof(int));
static_assert(sizeof(R<long>::g(1)) == sizeof(int));
