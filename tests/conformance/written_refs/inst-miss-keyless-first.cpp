// Companion to `inst-miss-keyed-first.cpp`: differs only by the `static_assert`s
// that instantiate K<Tag> and M<Tag> keyless before Consumer runs. Consumer
// then reuses both K<Tag> and M<Tag> instead of instantiating them itself.
// Consumer's `keys` lines must be byte-identical to `inst-miss-keyed-first.refs`
// (`unaccounted=1`, `unaccounted-misses=1`, same delegation; spec/ast.md
// §18.9.3, §18.14.12, WP-4999).
//
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: inst-miss-keyless-first.refs

template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<class T> auto edge_fn(int) -> typename enable_if<T::ok, char>::type;
template<class T> long edge_fn(...);
template<class T, class L = decltype([]{})> auto miss_fn(int) -> typename T::missing;
template<class T> long miss_fn(...);
template<class T> struct M {
  static constexpr bool value = sizeof(edge_fn<T>(0)) == 1 && sizeof(miss_fn<T>(0)) == 1;
};
template<class T> struct K : M<T> {
  static constexpr bool kval = M<T>::value;
};
struct Tag {};
template<bool B> struct BoolBox { using type = int; };
static_assert(!K<Tag>::kval);
static_assert(!M<Tag>::value);
template<class U> using Consumer = typename BoolBox<K<U>::kval || M<U>::value>::type;
Consumer<Tag> x1 = 0;
Consumer<Tag> x2 = 0;
