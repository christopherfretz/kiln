// Companion to `inst-miss-keyed-first.cpp`: differs only by `static_assert`
// instantiating K<Tag> (and transitively J<Tag>, M<Tag>) keyless before
// Consumer runs. Consumer names only K<U>::kval and reaches both J's and M's
// delegations and misses solely through carried `CallerEvent::Inst` links.
// Consumer's `keys` lines must be byte-identical to `inst-miss-keyed-first.refs`
// (`unaccounted=2`, `unaccounted-misses=2`, both delegations; spec/ast.md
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
static_assert(!K<Tag>::kval);
template<class U> using Consumer = typename BoolBox<K<U>::kval>::type;
Consumer<Tag> x1 = 0;
Consumer<Tag> x2 = 0;
