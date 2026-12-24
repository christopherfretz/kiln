// A known gap (WP-5614): the written `->` of a member splice `p->[: r :]`
// ([expr.ref]/1, P2996) has a dependent entry but no row in a substitution
// (spec/ast.md §18.14.12). A satisfaction and a match that succeeds are
// charged for it. A partial match or a deduction that FAILS after the `->`
// was applied reads as complete although it does not name the `->`, not even
// an `operator->` it called; the twin with a name does. The keys below are
// recorded as they read today, not as they should.
//@ std: c++26
//@ args: -freflection -fkiln-written-ref-keys
//@ skip(clang): clang does not implement P2996 reflection
//@ written-refs: failed-attempt-arrow-splice.refs

template <class...> using void_t = void;
template <class T> T dv() noexcept;

struct S { int size; template <class U> void g(); };
struct Z { int other; };
struct ToS { S *operator->(); };
struct ToZ { Z *operator->(); };

// (1) `ToZ::operator->` is called, then `Z` has no member `S::size`.
template <class T, class = void> struct Sp { static constexpr bool v = false; };
template <class T> struct Sp<T, void_t<decltype(dv<T>()->[:^^S::size:])>> { static constexpr bool v = true; };
template <class T, class = void> struct Tw { static constexpr bool v = false; };
template <class T> struct Tw<T, void_t<decltype(dv<T>()->size)>> { static constexpr bool v = true; };
static_assert(!Sp<ToZ>::v && !Tw<ToZ>::v);
static_assert(!Sp<Z *>::v && !Tw<Z *>::v);
template <class T> auto sp(int) -> decltype(dv<T>()->[:^^S::size:]);
template <class T> char sp(...);
static_assert(sizeof(sp<ToZ>(0)) == 1);

// (2) The same with `template` before the splice.
template <class T, class = void> struct St { static constexpr bool v = false; };
template <class T> struct St<T, void_t<decltype(dv<T>()->template [:^^S::g:]<int>())>> { static constexpr bool v = true; };
static_assert(!St<ToZ>::v);

// (3) Charged: a match that succeeds, and a satisfaction either way.
static_assert(Sp<ToS>::v && Tw<ToS>::v);
template <class T> concept SpSat = requires { dv<T>()->[:^^S::size:]; };
static_assert(SpSat<ToS> && !SpSat<ToZ>);
