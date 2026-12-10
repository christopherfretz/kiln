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

// Qualified and first-type-name forms: `N::X::~X` on an unrelated class or a
// scalar, `B0::~B0` (a virtual destructor) on an unrelated class with a
// private destructor or a scalar, and `I::~I` with `I` a scalar alias on
// another scalar. Every name is bound before the check fails.
namespace N { struct X { ~X(); }; }
using I = int;
struct B0 { virtual ~B0(); };
struct Priv { private: ~Priv(); };
template <class T, class = void> struct QN { static constexpr bool v = false; };
template <class T> struct QN<T, void_t<decltype(dv<T &>().N::X::~X())>> { static constexpr bool v = true; };
static_assert(!QN<int>::v, "");
static_assert(!QN<Z>::v, "");
template <class T, class = void> struct QB { static constexpr bool v = false; };
template <class T> struct QB<T, void_t<decltype(dv<T &>().B0::~B0())>> { static constexpr bool v = true; };
static_assert(QB<B0>::v, "");
static_assert(!QB<Priv>::v, "");
static_assert(!QB<int>::v, "");
template <class T, class = void> struct QI { static constexpr bool v = false; };
template <class T> struct QI<T, void_t<decltype(dv<T &>().I::~I())>> { static constexpr bool v = true; };
static_assert(QI<int>::v, "");
static_assert(!QI<long>::v, "");
// A private destructor fails its access check.
static_assert(!Q<Priv>::v, "");

// `->~T` on a pointer. With `T` = `int &` the object expression forms
// `int &*` and fails before the check: no key, as for `Q<void>`.
template <class T, class = void> struct PT { static constexpr bool v = false; };
template <class T> struct PT<T, void_t<decltype(dv<T *>()->~T())>> { static constexpr bool v = true; };
static_assert(PT<int>::v, "");
static_assert(PT<Z>::v, "");
static_assert(!PT<int &>::v, "");

// `->~X` and `->N::X::~X` on a pointer whose pointee is not `X`: the check
// fails after the builtin `->`, whose row is recorded only on success, so
// the Failed key stays charged (unaccounted, fail-closed).
template <class T, class = void> struct PX { static constexpr bool v = false; };
template <class T> struct PX<T, void_t<decltype(dv<T *>()->~X())>> { static constexpr bool v = true; };
static_assert(PX<X>::v, "");
static_assert(!PX<Z>::v, "");
static_assert(!PX<int>::v, "");
template <class T, class = void> struct PN { static constexpr bool v = false; };
template <class T> struct PN<T, void_t<decltype(dv<T *>()->N::X::~X())>> { static constexpr bool v = true; };
static_assert(!PN<Z>::v, "");
static_assert(!PN<int>::v, "");

// `T::~T` on a non-dependent `int &` object. `QT<long>` and `QT<Z>` commit
// no key: §18.14.12 commits a `Failed` key only when the substitution
// reached at least one lookup, delegation or miss, and these reach none (the
// object is non-dependent and `T` is recorded only on the pattern). With no
// buffered evidence nothing is lost, and the verifier is silent.
template <class T, class = void> struct QT { static constexpr bool v = false; };
template <class T> struct QT<T, void_t<decltype(dv<int &>().T::~T())>> { static constexpr bool v = true; };
static_assert(QT<int>::v, "");
static_assert(!QT<long>::v, "");
static_assert(!QT<Z>::v, "");
