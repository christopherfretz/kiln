// The initializer `P<T>` of a variable template names one specialization of
// another variable template (WP-5820, spec/ast.md §18.14.11). Its `var-init`
// key commits with a count and an edge to the key of every partial
// specialization tried for `P`, so the reader has a record of the read and
// `cert` stays 0 through it. The count stays because the keys below do not
// count every read of a specialization's definition: the answers below flip
// without an explicit specialization behind the base of `Y<int>`
// (twin: var-init-template-id.cpp).
// KNOWN GAP (WP-5834): the keys `sat:S<Y<int>>`, `sat:P..<Y<int>>` and
// `partial:P<Y<int>>` are `cert=1` in both files although their answer
// flips. The goldens hold that as today's result, not as a correct one.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: var-init-template-id-spec.refs

template <class T> concept Any = true;
template <class T> concept S = Any<T> && requires(T &t) { { t.~T() } noexcept; };
template <class T> struct Q { ~Q() noexcept(false); };
template <> struct Q<int> { ~Q(); };
template <class T> struct Y : Q<T> {};
template <class T> constexpr bool P = false;
template <class T> requires S<T> constexpr bool P<T> = true;

template <class T> constexpr bool D = P<T>;  // has partials; the primary is used
template <class T> constexpr bool D<T &> = true;
template <class T> constexpr bool N = (P<T>);  // no partials, parentheses
template <class T> constexpr bool F = false;  // made from a partial: no key
template <class T> constexpr bool F<T *> = P<T>;
template <class T> constexpr bool X = P<T>;  // explicit specialization: no key
template <> constexpr bool X<char> = true;
template <class T> constexpr bool W = P<T> && true;  // more than a template-id: withheld
template <class T> constexpr bool R = D<T>;  // a second level

// The form of libstdc++'s `std::destructible`: the `requires`-expression in the
// partial specialization itself adds a count to both keys.
namespace detail {
template <class T> constexpr bool impl = false;
template <class T> requires requires(T &t) { { t.~T() } noexcept; } constexpr bool impl<T> = true;
template <class T> constexpr bool destructible = impl<T>;
template <class T> constexpr bool destructible<T &> = true;
template <class T, decltype(sizeof(0)) N> constexpr bool destructible<T[N]> = destructible<T>;
}

template <class T> concept Destructible = detail::destructible<T>;
template <class T> concept CD = D<T>;
template <class T> concept CN = N<T>;
template <class T> concept CF = F<T *>;
template <class T> concept CX = X<T>;
template <class T> concept CW = W<T>;
template <class T> concept CR = R<T>;

static_assert(CD<Y<int>>);
static_assert(CN<Y<int>>);
static_assert(CF<Y<int>>);
static_assert(CX<char>);
static_assert(CW<Y<int>>);
static_assert(CR<Y<int>>);
static_assert(Destructible<Y<int>>);
