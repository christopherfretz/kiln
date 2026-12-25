// Late `~Q` pseudo-destructor on a scalar and `->~X` on a class object in a
// partial specialization's `void_t` argument and function template deduction
// ([expr.prim.id.dtor]/2, [expr.ref]/2, [over.ref]/1,
// [temp.spec.partial.match]/2, spec/ast.md §18.14.12, WP-5030):
//
// - A late `~Q`, `.T::~Q`, or `.~C<int>` on a non-class object (`int`, `En`,
//   `int *`, `int[2]`) reads no object class and records an `(unresolved)` row
//   for `Q`/`C`, committing a complete Failed key (`unaccounted=0`); on an
//   incomplete class (`Inc`) it records `naming=Inc` and charges (WP-5834).
// - `->~X`, `->~Q`, or `->~C<int>` on a class object commits a Failed key that
//   records every selected `operator->` call when the chain finishes on a
//   pointer or scalar (`ArrowToYPtr`, `Arrow2HopPtr`, `ArrowToInt`,
//   `ArrowPriv`, `PInt`) and one `(unresolved)` row for `->` whenever
//   `operator->` lookup fails in a class (`Z`, `ArrowToY`, `Arrow2HopBad`,
//   `ArrowDel`, `ArrowCirc`, `Inc`): complete in both cases (WP-5603).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: pseudo-dtor-late-and-arrow-attempt.refs

template <class...> using void_t = void;
template <class T> T &&dv() noexcept;

struct W { using Q = W; ~W(); };
struct Z { ~Z(); };
struct X { ~X(); };
struct Y { ~Y(); };
struct ArrowToY { Y operator->(); };
struct ArrowToInt { int operator->(); };
struct ArrowToXPtr { X *operator->(); };
struct ArrowToYPtr { Y *operator->(); };
struct Arrow2HopPtr { ArrowToYPtr operator->(); };
struct Arrow2HopBad { ArrowToY operator->(); };
struct ArrowPriv { private: X *operator->(); };
struct ArrowDel { X *operator->() = delete; };
struct ArrowCirc { ArrowCirc operator->(); };
struct PInt { int *operator->(); };
enum En { e0 };
struct Inc;

// (1a) Late unqualified `~Q`: complete Failed key on non-class objects (`int`,
// `En`, `int *`, `int[2]`), `naming=Z` on class without `Q`, `naming=Inc` on
// incomplete class.
template <class T, class = void> struct L { static constexpr bool v = false; };
template <class T> struct L<T, void_t<decltype(dv<T &>().~Q())>> { static constexpr bool v = true; };
static_assert(L<W>::v, "");
static_assert(!L<Z>::v, "");
static_assert(!L<int>::v, "");
static_assert(!L<En>::v, "");
static_assert(!L<int *>::v, "");
static_assert(!L<int[2]>::v, "");
static_assert(!L<Inc>::v, "");

// (1b) Late `.T::~Q`: complete Failed key on scalar (`int`).
template <class T, class = void> struct LT { static constexpr bool v = false; };
template <class T> struct LT<T, void_t<decltype(dv<T &>().T::~Q())>> { static constexpr bool v = true; };
static_assert(LT<W>::v, "");
static_assert(!LT<Z>::v, "");
static_assert(!LT<int>::v, "");

// (1c) Late template-id `.~C<int>`: complete Failed key on scalar (`int`) and class (`Z`).
template <class T, class = void> struct LC { static constexpr bool v = false; };
template <class T> struct LC<T, void_t<decltype(dv<T &>().~C<int>())>> { static constexpr bool v = true; };
static_assert(!LC<int>::v, "");
static_assert(!LC<Z>::v, "");

// (2a) `->~X` on class objects and scalars: the `operator->` selections are
// recorded, or one `(unresolved)` row whenever `operator->` lookup fails in a
// class (`Z`, `ArrowToY`, `Arrow2HopBad`, `ArrowDel`, `ArrowCirc`, `Inc`) or
// on a non-pointer scalar (`int`); complete in both cases (WP-5603).
template <class T, class = void> struct E { static constexpr bool v = false; };
template <class T> struct E<T, void_t<decltype(dv<T &>()->~X())>> { static constexpr bool v = true; };
static_assert(E<ArrowToXPtr>::v, "");
static_assert(!E<ArrowToYPtr>::v, "");
static_assert(!E<Arrow2HopPtr>::v, "");
static_assert(!E<ArrowToInt>::v, "");
static_assert(!E<ArrowPriv>::v, "");
static_assert(!E<Z>::v, "");
static_assert(!E<ArrowToY>::v, "");
static_assert(!E<Arrow2HopBad>::v, "");
static_assert(!E<ArrowDel>::v, "");
static_assert(!E<ArrowCirc>::v, "");
static_assert(!E<Inc>::v, "");
static_assert(!E<int>::v, "");

// (2b) Combined `->~Q`: complete Failed key when `operator->` chain ends on a
// non-class pointer (`PInt`), and on `W`, `Z`, and `int` (WP-5603).
template <class T, class = void> struct EL { static constexpr bool v = false; };
template <class T> struct EL<T, void_t<decltype(dv<T &>()->~Q())>> { static constexpr bool v = true; };
static_assert(!EL<PInt>::v, "");
static_assert(!EL<W>::v, "");
static_assert(!EL<Z>::v, "");
static_assert(!EL<int>::v, "");

// (2c) Combined late template-id `->~C<int>`: complete Failed key on `PInt`.
template <class T, class = void> struct EC { static constexpr bool v = false; };
template <class T> struct EC<T, void_t<decltype(dv<T &>()->~C<int>())>> { static constexpr bool v = true; };
static_assert(!EC<PInt>::v, "");

// (3) Function template deduction for both forms.
template <class T> auto fl(int) -> decltype(dv<T &>().~Q(), 1) { return 1; }
template <class T> int fl(...) { return 2; }
template <class T> auto fe(int) -> decltype(dv<T &>()->~X(), 1) { return 1; }
template <class T> int fe(...) { return 2; }
int use_deduce() { return fl<int>(0) + fe<Z>(0) + fe<ArrowToY>(0); }
