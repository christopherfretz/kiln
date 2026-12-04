// [expr.prim.req.general]/5, [expr.prim.req.compound]/1.3,
// [temp.spec.partial.match]/2: a failed requirement yields a valid bool
// argument for partial specialization matching.
//@ expect: compile-ok
//@ std: c++20

template<class A, class B> concept Same = __is_same(A, B);
struct MissingType { static constexpr int k = 0; };
struct WrongType { static constexpr int k = 0; using Type = short; };
struct MatchingType { static constexpr int k = 0; using Type = const int&; };
struct MissingOperand { using Type = const int&; };

template<class T, bool> struct Compound { static constexpr int v = 0; };
template<class T>
struct Compound<T, requires { { T::k } -> Same<typename T::Type>; }> {
  static constexpr int v = 1;
};
static_assert(Compound<MissingType, false>::v == 1);
static_assert(Compound<MissingType, true>::v == 0);
static_assert(Compound<WrongType, false>::v == 1);
static_assert(Compound<WrongType, true>::v == 0);
static_assert(Compound<MatchingType, false>::v == 0);
static_assert(Compound<MatchingType, true>::v == 1);
static_assert(Compound<MissingOperand, false>::v == 1);

template<class, int N> concept Zero = N == 0;
struct LargeValue { static constexpr long long n = 1LL << 40; };
struct ZeroValue { static constexpr int n = 0; };
template<class T, bool> struct Converted { static constexpr int v = 0; };
template<class T>
struct Converted<T, requires { { T::n } -> Zero<T::n>; }> {
  static constexpr int v = 1;
};
static_assert(Converted<LargeValue, false>::v == 1);
static_assert(Converted<LargeValue, true>::v == 0);
static_assert(Converted<ZeroValue, true>::v == 1);

template<class T, bool> struct Nested { static constexpr int v = 0; };
template<class T>
struct Nested<T, requires { requires Same<decltype((T::k)), typename T::Type>; }> {
  static constexpr int v = 1;
};
static_assert(Nested<MissingType, false>::v == 1);
static_assert(Nested<MissingType, true>::v == 0);
static_assert(Nested<WrongType, false>::v == 1);
static_assert(Nested<MatchingType, true>::v == 1);

template<class T> constexpr int f() { return 0; }
template<class T> requires requires { { T::k } -> Same<typename T::Type>; }
constexpr int f() { return 1; }
static_assert(f<MissingType>() == 0);
static_assert(f<WrongType>() == 0);
static_assert(f<MatchingType>() == 1);
