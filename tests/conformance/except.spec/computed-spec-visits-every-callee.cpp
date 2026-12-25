// The computed exception specification of an implicitly declared, defaulted
// or inheriting member instantiates the specification of every member it
// calls ([except.spec]/7-8), also after one that may throw: what a later
// subobject's specification or default member initializer completes is
// complete afterwards. `Tr<T>::value` instantiates `Q<T>::a`, which completes
// the array's type; `Tr<Y>::value` does not (WP-5829).
//@ std: c++20

struct X { int v; };
struct Y { int v; };
template <class T> T &dv() noexcept;

// default, members
namespace n0 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { P() noexcept(false); };
template <class T> struct B { B() noexcept(Tr<T>::value); };
template <class T> struct M { P a; B<T> t; };
template <class T, class = decltype(M<T>())> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(M<Y>()));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n0

// default, bases
namespace n1 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { P() noexcept(false); };
template <class T> struct B { B() noexcept(Tr<T>::value); };
template <class T> struct M : P, B<T> {};
template <class T, class = decltype(M<T>())> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(M<Y>()));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n1

// default member initializer of a later member
namespace n2 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { P() noexcept(false); };
template <class T> struct B { bool b = Tr<T>::value; };
template <class T> struct M { P a; B<T> t; };
template <class T, class = decltype(M<T>())> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(M<Y>()));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n2

// an initializer that may throw first
namespace n3 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { P(); };
template <class T> struct B { B() noexcept(Tr<T>::value); };
template <class T> struct M { static int f(); int i = f(); B<T> t; };
template <class T, class = decltype(M<T>())> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(M<Y>()));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n3

// copy
namespace n4 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { P(const P &) noexcept(false); };
template <class T> struct B { B(const B &) noexcept(Tr<T>::value); };
template <class T> struct M { P a; B<T> t; };
template <class T, class = decltype(M<T>(dv<const M<T>>()))> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(M<Y>(dv<const M<Y>>())));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n4

// move
namespace n5 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { P(P &&) noexcept(false); };
template <class T> struct B { B(B &&) noexcept(Tr<T>::value); };
template <class T> struct M { P a; B<T> t; };
template <class T, class = decltype(M<T>(static_cast<M<T> &&>(dv<M<T>>())))> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(M<Y>(static_cast<M<Y> &&>(dv<M<Y>>()))));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n5

// destructor
namespace n6 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { ~P() noexcept(false); };
template <class T> struct B { ~B() noexcept(Tr<T>::value); };
template <class T> struct M { P a; B<T> t; };
template <class T, class = decltype(dv<M<T>>().~M())> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(dv<M<Y>>().~M()));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n6

// destructor that overrides one that may throw
namespace n7 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { virtual ~P() noexcept(false); };
template <class T> struct B { ~B() noexcept(Tr<T>::value); };
template <class T> struct M : P { B<T> t; };
template <class T, class = decltype(dv<M<T>>().~M())> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(dv<M<Y>>().~M()));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n7

// copy assignment
namespace n8 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { P &operator=(const P &) noexcept(false); };
template <class T> struct B { B &operator=(const B &) noexcept(Tr<T>::value); };
template <class T> struct M { P a; B<T> t; };
template <class T, class = decltype(dv<M<T>>() = dv<const M<T>>())> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(dv<M<Y>>() = dv<const M<Y>>()));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n8

// inheriting
namespace n9 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { P(int) noexcept(false); P(); };
template <class T> struct B { B() noexcept(Tr<T>::value); };
template <class T> struct M : P { using P::P; B<T> t; };
template <class T, class = decltype(M<T>(1))> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(M<Y>(1)));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n9

// the subobject that may throw last
namespace n10 {
template <class T> struct Q { static int a[]; };
template <class T> int Q<T>::a[sizeof(T)] = {};
template <class T> struct Tr { static constexpr bool value = sizeof(Q<T>::a) > 0; };
template <> struct Tr<Y> { static constexpr bool value = true; };
struct P { P() noexcept(false); };
template <class T> struct B { B() noexcept(Tr<T>::value); };
template <class T> struct M { B<T> t; P a; };
template <class T, class = decltype(M<T>())> struct S { using type = decltype(Q<T>::a); };
static_assert(!noexcept(M<Y>()));
static_assert(__is_same(S<X>::type, int[4]));
static_assert(__is_same(S<Y>::type, int[]));
} // namespace n10
