// The program of attempt-repeat-open-alias.cpp for a partial specialization
// (WP-5613, WP-5763, spec/ast.md §18.14.12): the partial specialization of
// `M` is matched with the first attempt's closure while the match with the
// second attempt's closure is open, and both have one key. Their rows
// differ, so the key is diverged and carries no certificate.
//@ std: c++20
//@ args: -fkiln-written-ref-keys --target=x86_64-unknown-linux-gnu
//@ written-refs: attempt-repeat-open-partial.refs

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

template <class T, class = void> struct M { static constexpr int v = 0; };
template <class T> struct M<T, typename Step<T, done<T>(0)>::none> { static constexpr int v = 1; };
template <class T, class R = R1> auto h(T *) -> typename M<typename Un<decltype(leak(R{}))>::type>::none;
template <class T> auto f(T t) -> typename M<typename G<decltype([] { return 0; })>::type>::none;

template <class T> struct Step<T, true> {};
template <class T> struct Step<T, false> {
  char d[sizeof(Def<sizeof(T) * 0>)];
  struct Tag : R1 { T *p; };
  char a[sizeof(h(static_cast<T *>(nullptr)))];
};
static_assert(sizeof(f(0)) == 1);
struct More;
static_assert(sizeof(f(0)) == 1);
