// A pseudo-destructor call in a partial specialization's `void_t` argument.
// A match that fails only at the destructor check (`dv<int &>().~X()`, an
// `int` object named by `~X` or `~T` with `T` = `int &`,
// [expr.prim.id.dtor]/2, [expr.ref]/2) looks up no written name there: it
// commits a Failed PartialMatch (or Deduction) key with no failing entry, as
// a deleted destructor does, and does not poison it. A failure in the
// object expression (`dv<void &>()`) is the object's own, as for any member
// access (spec/ast.md §18.14.12, [temp.spec.partial.match]/2, WP-5029).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: pseudo-dtor-void-t-attempt.refs

template <class...> using void_t = void;
template <class T> T &&dv() noexcept;
struct X { ~X(); };
struct Z { ~Z(); };
struct Del { ~Del() = delete; };

// `~X`: a non-dependent destroyed type.
template <class T, class = void> struct P { static constexpr bool v = false; };
template <class T> struct P<T, void_t<decltype(dv<T &>().~X())>> { static constexpr bool v = true; };
static_assert(P<X>::v, "");
static_assert(!P<int>::v, "");
static_assert(!P<Z>::v, "");

// `~T`: the destroyed type is the template parameter.
template <class T, class = void> struct Q { static constexpr bool v = false; };
template <class T> struct Q<T, void_t<decltype(dv<T &>().~T())>> { static constexpr bool v = true; };
static_assert(Q<X>::v, "");
static_assert(Q<int>::v, "");
static_assert(!Q<int &>::v, "");
static_assert(!Q<Del>::v, "");
static_assert(!Q<void>::v, "");

// The same check under function template deduction.
template <class T> auto f(int) -> decltype(dv<T &>().~T(), 1) { return 1; }
template <class T> int f(...) { return 2; }
int uf() { return f<int>(0) + f<int &>(0); }
