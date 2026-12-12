// Companion to `inst-reuse-prior-caller-f-first.cpp`: calls `g` first so `g`
// instantiates K<Tag> and M<Tag> directly, then `f` reuses both. `g`'s key
// lines (header, failure, and delegation) match `inst-reuse-prior-caller-f-first.refs`
// (spec/ast.md §18.9.3, §18.14.12, WP-4999).
//
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: inst-reuse-prior-caller-g-first.refs

template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool v> struct bool_c { static constexpr bool value = v; };
template<class T> auto edge_fn(int) -> typename enable_if<T::ok, bool_c<true>>::type;
template<class T> auto edge_fn(...) -> bool_c<false>;
template<class T> struct M : decltype(edge_fn<T>(0)) {};
template<class T> struct K : M<T> {
  static constexpr bool kval = false;
};
struct Tag {};
template<class T> auto f(T) -> typename enable_if<M<T>::value || K<T>::kval, int>::type;
long f(...);
template<class T> auto g(T) -> typename enable_if<K<T>::kval, int>::type;
long g(...);

long r1 = g(Tag{});
long r2 = f(Tag{});
