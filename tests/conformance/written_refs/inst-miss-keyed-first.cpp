// Three-level K : J : M where Consumer names only K<U>::kval (reaching J and M
// solely through K -> J -> M instantiation links). Both M and J record a
// delegated failed deduction (`edge_fn`, `edge2_fn`) and a keyless rejected
// attempt (`miss_fn`, `miss2_fn`, recording `CallerEvent::Miss`). Keyed-first
// order: Consumer instantiates K<Tag> -> J<Tag> -> M<Tag>. Must produce
// byte-identical Consumer `keys` lines (`unaccounted=2`, `unaccounted-misses=2`,
// both delegations) to `inst-miss-keyless-first.cpp` (spec/ast.md §18.9.3,
// §18.14.12, WP-4999).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: inst-miss-keyed-first.refs

template<bool B, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<class T> auto edge_fn(int) -> typename enable_if<T::ok, char>::type;
template<class T> long edge_fn(...);
template<class T, class L = decltype([]{})> auto miss_fn(int) -> typename T::missing;
template<class T> long miss_fn(...);
template<class T> auto edge2_fn(int) -> typename enable_if<T::ok2, char>::type;
template<class T> long edge2_fn(...);
template<class T, class L = decltype([]{})> auto miss2_fn(int) -> typename T::missing2;
template<class T> long miss2_fn(...);
template<class T> struct M {
  static constexpr bool value = sizeof(edge_fn<T>(0)) == 1 && sizeof(miss_fn<T>(0)) == 1;
};
template<class T> struct J : M<T> {
  static constexpr bool jval =
      M<T>::value || (sizeof(edge2_fn<T>(0)) == 1 && sizeof(miss2_fn<T>(0)) == 1);
};
template<class T> struct K : J<T> {
  static constexpr bool kval = J<T>::jval;
};
struct Tag {};
template<bool B> struct BoolBox { using type = int; };

template<class U> using Consumer = typename BoolBox<K<U>::kval>::type;
Consumer<Tag> x1 = 0;
Consumer<Tag> x2 = 0;
