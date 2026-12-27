// A failed key that holds two written `->` (spec/ast.md §18.14.12): one on a
// function named without a call, whose access succeeds only on the call kiln
// recovers it with (`T::sf->size`), and one of an access that fails after it
// (`dv<T *>()->nope`). The first has no row, a known gap (WP-5897), so no key
// here may be certified, whichever comes first. WP-5897 gives the first its
// right row, `(unresolved)`, and the keys their certificate. Each form is in a
// failed partial match, a failed satisfaction and a failed deduction.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-arrow-recovered.refs

template <class...> using void_t = void;
template <class T> T dv() noexcept;
template <bool> struct If { };
template <> struct If<true> { using type = void; };

struct S { int size; S *next; };
struct F { static S *sf(); S *pm; S *g(int); };

template <class T, int N, class = void> struct P { static constexpr bool v = false; };
template <int N> struct I { };

// (1) The recovered call is in the object of the failed access (WP-5897).
template <class T> struct P<T, 1, void_t<decltype(T::sf->next->nope)>> { static constexpr bool v = true; };
template <class T> concept C1 = requires { T::sf->next->nope; };
template <class T> auto d(I<1>) -> void_t<decltype(T::sf->next->nope)>;

// (2) The same, two accesses further in (WP-5897).
template <class T> struct P<T, 2, void_t<decltype(T::sf->next->next->nope)>> { static constexpr bool v = true; };
template <class T> concept C2 = requires { T::sf->next->next->nope; };
template <class T> auto d(I<2>) -> void_t<decltype(T::sf->next->next->nope)>;

// (3) It is in an argument of a call in the object (WP-5897).
template <class T> struct P<T, 3, void_t<decltype(dv<T *>()->g(T::sf->size)->nope)>> { static constexpr bool v = true; };
template <class T> concept C3 = requires { dv<T *>()->g(T::sf->size)->nope; };
template <class T> auto d(I<3>) -> void_t<decltype(dv<T *>()->g(T::sf->size)->nope)>;

// (4) Two template arguments (WP-5897).
template <class T> struct P<T, 4, void_t<decltype(T::sf->size), decltype(dv<T *>()->nope)>> { static constexpr bool v = true; };
template <class T> concept C4 = requires { typename void_t<decltype(T::sf->size), decltype(dv<T *>()->nope)>; };
template <class T> auto d(I<4>) -> void_t<decltype(T::sf->size), decltype(dv<T *>()->nope)>;

// (5) Two operands (WP-5897).
template <class T> struct P<T, 5, void_t<decltype(T::sf->size + dv<T *>()->nope)>> { static constexpr bool v = true; };
template <class T> concept C5 = requires { T::sf->size + dv<T *>()->nope; };
template <class T> auto d(I<5>) -> void_t<decltype(T::sf->size + dv<T *>()->nope)>;

// (6) Two failed requirements, the recovered call first (WP-5897).
template <class T> struct P<T, 6, typename If<requires { T::sf->size; } || requires { dv<T *>()->nope; }>::type> { static constexpr bool v = true; };
template <class T> concept C6 = requires { T::sf->size; } || requires { dv<T *>()->nope; };
template <class T> auto d(I<6>) -> typename If<requires { T::sf->size; } || requires { dv<T *>()->nope; }>::type;

// (7) The same, the recovered call second (WP-5897).
template <class T> struct P<T, 7, typename If<requires { dv<T *>()->nope; } || requires { T::sf->size; }>::type> { static constexpr bool v = true; };
template <class T> concept C7 = requires { dv<T *>()->nope; } || requires { T::sf->size; };
template <class T> auto d(I<7>) -> typename If<requires { dv<T *>()->nope; } || requires { T::sf->size; }>::type;

// (8) Two template arguments, the recovered call second. The first ends a
// partial match and a deduction, whose keys are complete without the second.
template <class T> struct P<T, 8, void_t<decltype(dv<T *>()->nope), decltype(T::sf->size)>> { static constexpr bool v = true; };
template <class T> concept C8 = requires { typename void_t<decltype(dv<T *>()->nope), decltype(T::sf->size)>; };
template <class T> auto d(I<8>) -> void_t<decltype(dv<T *>()->nope), decltype(T::sf->size)>;

template <class T> char d(...);
static_assert(!P<F, 1>::v && !P<F, 2>::v && !P<F, 3>::v && !P<F, 4>::v);
static_assert(!P<F, 5>::v && !P<F, 6>::v && !P<F, 7>::v && !P<F, 8>::v);
static_assert(!C1<F> && !C2<F> && !C3<F> && !C4<F> && !C5<F> && !C6<F> && !C7<F> && !C8<F>);
static_assert(sizeof(d<F>(I<1>())) == 1 && sizeof(d<F>(I<2>())) == 1 && sizeof(d<F>(I<3>())) == 1 && sizeof(d<F>(I<4>())) == 1);
static_assert(sizeof(d<F>(I<5>())) == 1 && sizeof(d<F>(I<6>())) == 1 && sizeof(d<F>(I<7>())) == 1 && sizeof(d<F>(I<8>())) == 1);
