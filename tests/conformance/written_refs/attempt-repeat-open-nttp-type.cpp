// The program of attempt-repeat-open-alias.cpp for the type of a non-type
// template parameter (WP-5613, WP-5763, spec/ast.md §18.14.12): the type of
// `V` of `H` is substituted with the first attempt's closure while the
// substitution with the second attempt's closure is open, and both have one
// key. Their rows differ, so the key is diverged and carries no certificate.
//@ std: c++20
//@ args: -fkiln-written-ref-keys --target=x86_64-unknown-linux-gnu
//@ written-refs: attempt-repeat-open-nttp-type.refs

struct R0 { friend constexpr bool fl(R0); };
template <int> struct Def { friend constexpr bool fl(R0) { return true; } };
template <class T, class R = R0, bool = fl(R{})> constexpr bool done(int) { return true; }
template <class T> constexpr bool done(...) { return false; }
struct R1 { friend constexpr auto leak(R1); };
template <class T> struct Leak { friend constexpr auto leak(R1) { return static_cast<T *>(nullptr); } };
template <class T> struct Un;
template <class T> struct Un<T *> { using type = T; };
template <class T, class R = R1, class = decltype(leak(R{}))> constexpr bool armed(int) { return true; }
template <class T> constexpr bool armed(...) { return false; }
template <class T, bool> struct Gate { char x[sizeof(Leak<T>)]; };
template <class T> struct Gate<T, true> { using type = T; };
template <class C, bool B = armed<C>(0)> struct G : Gate<C, B> {};
template <class T, bool> struct Step;
char f(...);
char h(...);

template <class T, typename Step<T, done<T>(0)>::none V> struct H {};
template <class T, class R = R1> auto h(T *) -> H<typename Un<decltype(leak(R{}))>::type, 0>;
template <class T> auto f(T t) -> H<typename G<decltype([] { return 0; })>::type, 0>;

template <class T> struct Step<T, true> {};
template <class T> struct Step<T, false> {
  char d[sizeof(Def<sizeof(T) * 0>)];
  struct Tag : R1 { T *p; };
  char a[sizeof(h(static_cast<T *>(nullptr)))];
};
static_assert(sizeof(f(0)) == 1);
struct More;
static_assert(sizeof(f(0)) == 1);
