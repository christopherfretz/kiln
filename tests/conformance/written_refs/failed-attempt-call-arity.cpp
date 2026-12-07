// Failed attempts set `at=` for call-arity failures across static member,
// non-static member, and single-candidate ADL calls ([temp.deduct.general]/8,
// [expr.call]/6, [over.match.viable]/2).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-call-arity.refs

template<class...> using void_t = void;
template<class T> T &&declval();

namespace n {
struct X {
  static int f(int);
  int g(int);
};
int probe(X);
} // namespace n

template<class T, class = void>
struct TooManyStatic { static constexpr bool value = false; };
template<class T>
struct TooManyStatic<T, void_t<decltype(T::f(1, 2))>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct TooFewMember { static constexpr bool value = false; };
template<class T>
struct TooFewMember<T, void_t<decltype(declval<T>().g())>> {
  static constexpr bool value = true;
};

template<class T, class = void>
struct WrongArityAdl { static constexpr bool value = false; };
template<class T>
struct WrongArityAdl<T, void_t<decltype(probe(T{}, 1))>> {
  static constexpr bool value = true;
};

static_assert(!TooManyStatic<n::X>::value);
static_assert(!TooFewMember<n::X>::value);
static_assert(!WrongArityAdl<n::X>::value);
