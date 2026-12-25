// The closures `L1` and `L2` come from one lambda-expression: the first
// attempt to deduce `f` makes `L1` and fails, the second makes `L2`. A key
// names the first attempt's closure in both, so `Q<L1>` and `Q<L2>` have one
// base-clause key and `Plain<L1>` and `Plain<L2>` one satisfaction key. But
// the program compares the argument with `L2`, and what only `L2` uses can
// change (temp.deduct.general/repeated-attempt-closure-compared.cpp). So the
// key is diverged and carries no certificate (WP-6333, spec/ast.md 18.14.1).
//@ std: c++20
//@ args: -fkiln-written-ref-keys --target=x86_64-unknown-linux-gnu
//@ written-refs: attempt-name-compare.refs

template <class X> struct Tr {};
template <int N> struct R { friend constexpr auto leak(R); };
// Complete before a lookup finds its friend: a mark is taken at the name, and
// a class that the operand completes comes after it (WP-6615).
static_assert(sizeof(R<1>) == 1 && sizeof(R<2>) == 1);
template <int N, class T> struct Leak { friend constexpr auto leak(R<N>) { return static_cast<T *>(nullptr); } };
struct Inc;
template <class T> struct Dep { using type = Inc; };
template <class T, int = sizeof(typename Dep<T>::type)> constexpr bool armed(int) { return true; }
template <class T> constexpr bool armed(...) { return false; }
template <class T, bool> struct Gate { char x[sizeof(Leak<1, T>)]; char y[sizeof(Tr<T>)]; };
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

template <bool> struct Sel {};
template <> struct Sel<true> {};
template <class X> struct Q : Sel<__is_same(X, L2)> {};
static_assert(sizeof(Q<L1>) == 1);
static_assert(sizeof(Q<L2>) == 1);

template <class X> requires (__is_same(X, L2)) struct Tr<X> {};
template <class X> concept Plain = !__is_polymorphic(Tr<X>);
static_assert(Plain<L1>);
static_assert(Plain<L2>);
