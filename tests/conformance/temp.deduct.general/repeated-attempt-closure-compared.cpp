// written_refs/attempt-name-compare.cpp with other definitions for `L2` alone:
// the two static assertions about it fail, those about `L1` hold (WP-6333). A
// certified key for the two would have hidden the edits.
//@ verify
//@ std: c++20

template <class X> struct Tr {};
template <int N> struct R { friend constexpr auto leak(R); };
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
template <> struct Sel<true> { int i; };
template <class X> struct Q : Sel<__is_same(X, L2)> {};
static_assert(sizeof(Q<L1>) == 1);
static_assert(sizeof(Q<L2>) == 1); // expected-error {{static assertion failed}} \
                                 // expected-note {{expression evaluates to}}

template <class X> requires (__is_same(X, L2)) struct Tr<X> { virtual void vf(); };
template <class X> concept Plain = !__is_polymorphic(Tr<X>);
static_assert(Plain<L1>);
static_assert(Plain<L2>); // expected-error {{static assertion failed}} \
                          // expected-note {{does not satisfy 'Plain'}} \
                          // expected-note@-2 {{evaluated to false}}
