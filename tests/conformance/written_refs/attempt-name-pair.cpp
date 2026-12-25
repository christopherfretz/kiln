// The closures `L1` and `L2` come from one lambda-expression: the first
// attempt to deduce `f` makes `L1` and fails, the second makes `L2`. A key
// names the first attempt's closure in both, so `Pair<L2, L1>` gets the name
// of `Pair<L1, L1>`. The two are different specializations, and only one of
// them brings `B0`'s friend `dc` by argument-dependent lookup. So their
// shared key is diverged and carries no certificate, whichever comes first;
// its recorded spelling has the first attempt's closure too (WP-6333,
// spec/ast.md 18.14.1).
//@ std: c++20
//@ args: -fkiln-written-ref-keys --target=x86_64-unknown-linux-gnu
//@ written-refs: attempt-name-pair.refs

struct No {};
struct B0 { friend char dc(B0, No *); };
struct B1 {};
template <class X, class Y> struct Pair : B0 {};
template <class X> struct Pair<X, X> : B1 {};
char dc(...);
template <int N> struct R { friend constexpr auto leak(R); };
// Complete before a lookup finds its friend: a mark is taken at the name, and
// a class that the operand completes comes after it (WP-6615).
static_assert(sizeof(R<1>) == 1 && sizeof(R<2>) == 1);
template <int N, class T> struct Leak { friend constexpr auto leak(R<N>) { return static_cast<T *>(nullptr); } };
struct Inc;
template <class T> struct Dep { using type = Inc; };
template <class T, int = sizeof(typename Dep<T>::type)> constexpr bool armed(int) { return true; }
template <class T> constexpr bool armed(...) { return false; }
template <class T, bool> struct Gate { char x[sizeof(Leak<1, T>)]; char y[sizeof(Pair<T, T>)]; };
template <class T> struct Gate<T, true> { char x[sizeof(Leak<2, T>)]; using type = char; };
template <class T, bool B = armed<T>(0)> struct G : Gate<T, B> {};
template <class T> auto f(T t) -> typename G<decltype([] { return 0; })>::type;
int f(...);
static_assert(sizeof(f(0)) == sizeof(int));
struct Inc {};
static_assert(sizeof(f(0)) == 1);

template <class T> struct Un;
template <class T> struct Un<T *> { using type = T; };
using L1 = Un<decltype(leak(R<1>{}))>::type;
using L2 = Un<decltype(leak(R<2>{}))>::type;
static_assert(!__is_same(L1, L2));

template <int N> struct Num { static constexpr int v = N; };
template <class T> using First = Num<sizeof(dc(T{}))>;
static_assert(First<Pair<L1, L1>>::v == 1);
static_assert(First<Pair<L2, L1>>::v == 1);

template <class T> using Last = Num<sizeof(dc(T{}))>;
static_assert(Last<Pair<L2, L1>>::v == 1);
static_assert(Last<Pair<L1, L1>>::v == 1);

// One line of the dump is a known fault, stored as it is today: the key of the
// match `partial:Pair<L1, L1>` has `cert=1`, although `Pair<L2, L1>` has the
// same name and does not match: a match that fails in the deduction has no key
// and marks none. WP-6754 makes that key diverged.
