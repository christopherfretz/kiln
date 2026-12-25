// [class.friend]/1, [temp.constr.atomic]: a member's constraint is asked while the
// class still has members to come, in its body, in a nested class, in a member defined
// outside it and between two of those. Each of them selects a private constructor.
//@ expect: compile-ok
//@ std: c++20
template <class Z> struct R;
class C {
  C(int) {}
  friend struct R<int>;

public:
  C();
};
#define MEMBER(n) \
  static int n(int) requires (sizeof(C(1)) > 0); \
  static char n(...);
template <class Z> struct R {
  MEMBER(g0)
  static decltype(sizeof(g0(1))) g1(int) requires (sizeof(C(1)) > 0);
  static char g1(...);
  struct N {
    static constexpr int v = sizeof(R::g0(1)) + 10 * sizeof(R<Z>::g1(1));
    MEMBER(h)
  };
  MEMBER(g2)
  static constexpr int w = sizeof(R<Z>::g2(1));
  static int g3(int) requires (sizeof(C(1)) > 0);
  static int g4(int) requires (sizeof(C(1)) > 0) && (sizeof(g3(1)) > 0);
  static char g3(...);
  static char g4(...);
};
static_assert(sizeof(R<int>::g3(1)) == sizeof(int));
static_assert(sizeof(R<long>::g3(1)) == sizeof(char));
template <class Z> int R<Z>::g3(int) requires (sizeof(C(1)) > 0) { return sizeof(C(1)); }
static_assert(sizeof(R<int>::g4(1)) == sizeof(int));
static_assert(sizeof(R<long>::g4(1)) == sizeof(char));
template <class Z> int R<Z>::g0(int) requires (sizeof(C(1)) > 0) { return sizeof(C(1)); }
static_assert(sizeof(R<int>::g0(1)) == sizeof(int));
static_assert(sizeof(R<long>::g0(1)) == sizeof(char));
static_assert(R<int>::w == sizeof(int));
static_assert(R<long>::w == sizeof(char));
static_assert(sizeof(R<int>::N::h(1)) == sizeof(int));
static_assert(sizeof(R<long>::N::h(1)) == sizeof(char));
static_assert(R<int>::N::v == sizeof(int) + 10 * sizeof(decltype(sizeof(0))));
static_assert(R<long>::N::v == 11);
static_assert(sizeof(R<int>::g1(1)) == sizeof(decltype(sizeof(0))));
static_assert(sizeof(R<long>::g1(1)) == sizeof(char));
int use = R<int>::g0(1) + R<int>::g3(1);
