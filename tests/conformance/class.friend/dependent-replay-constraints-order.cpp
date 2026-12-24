// [temp.constr.atomic]: private constructors in constraints that are asked twice,
// in either order of the befriended class and another one, and in the choice of the
// more constrained function.
//@ expect: compile-ok
//@ std: c++20
template <class Z> struct R;
class C {
  C(int) {}
  friend struct R<int>;
  friend struct R<short>;

public:
  C();
};
template <class T> concept Any = true;
template <class Z> struct R {
  static int g(int) requires (sizeof(C(1)) > 0);
  static char g(...);
  template <class T> requires (sizeof(C(1)) > 0) struct N {};
  template <class U> static constexpr bool has = requires { typename R<U>::template N<int>; };

  // The constrained one is more specialized, or not viable.
  static int more(int) requires Any<Z> && (sizeof(C(1)) > 0);
  static char more(int) requires Any<Z>;
};
static_assert(sizeof(R<long>::g(1)) == sizeof(char));
static_assert(sizeof(R<int>::g(1)) == sizeof(int));
static_assert(sizeof(R<long>::g(1)) == sizeof(char));
static_assert(sizeof(R<int>::g(1)) == sizeof(int));
static_assert(sizeof(R<short>::g(1)) == sizeof(int));
static_assert(!R<long>::has<long> && R<long>::has<int> && !R<int>::has<long> && R<int>::has<int>);
static_assert(!R<char>::has<long> && R<short>::has<short>);

static_assert(sizeof(R<long>::more(1)) == sizeof(char));
static_assert(sizeof(R<int>::more(1)) == sizeof(int));
static_assert(sizeof(R<long>::more(1)) == sizeof(char));
