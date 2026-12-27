// A name behind a qualifier that failed has no scope to be looked up in
// ([basic.lookup.qual.general]/1) and counts all the same: the key has no
// certificate. Withheld: what an alias drops in front of the failure is not
// substituted, and no line says so (spec/ast.md §18.14.15, "Known false
// certificates", point 4). Nor has a key with more text beside the failure.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-qualifier-member.refs

template <class...> using Void = void;
template <class T> struct Box { using type = T; };
template <class T> struct Is { using type = void; };

struct X {
  int i;
#ifdef PROOF
  struct missing {
    using type = int;
    static constexpr int value = 1;
    template <class T> struct apply {};
  };
#endif
};
struct Other {};
int hit(Other);
#ifdef PROOF
int miss(X);
int hit(X);
#endif

template <class T, class = void> struct C { static constexpr bool v = false; };
template <class T> struct C<T, Void<typename T::missing::type>> { static constexpr bool v = true; };

template <class T, class = void> constexpr bool V = false;
template <class T> constexpr bool V<T, Void<typename T::missing::type>> = true;

template <class T, class = void> constexpr bool Value = false;
template <class T> constexpr bool Value<T, Void<decltype(T::missing::value)>> = true;

template <class T, class = void> constexpr bool Operand = false;
template <class T> constexpr bool Operand<T, typename Is<decltype(miss(T()))>::type> = true;

template <class T> auto f(T) -> typename Box<typename T::missing>::type;
long f(...);

template <class T, class = void> constexpr bool Apply = false;
template <class T>
constexpr bool Apply<T, Void<typename T::missing::template apply<Box<T>>>> = true;

template <class T, class = void> constexpr bool Beside = false;
template <class T>
constexpr bool Beside<T, typename Is<decltype(miss(T()) + hit(T()))>::type> = true;

#ifdef PROOF
constexpr bool given = true;
#else
constexpr bool given = false;
#endif
static_assert(C<X>::v == given);
static_assert(V<X> == given);
static_assert(Value<X> == given);
static_assert(Operand<X> == given);
static_assert(__is_same(decltype(f(X())), long) != given);
static_assert(Apply<X> == given);
static_assert(Beside<X> == given);
