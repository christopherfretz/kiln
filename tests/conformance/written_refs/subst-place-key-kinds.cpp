// WP-4981: every key kind gets a place list or a `PLACE_INCOMPLETE` reason:
// alias, default-argument and non-type parameter type keys at the written
// template-id, satisfaction keys at each call that checks them (a cached
// result placed again), `class-definition` in a class template's members, and
// `unswept:spec-replay` in a function template's body.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-place-key-kinds.refs

namespace n {
template <class T> concept small = sizeof(T) <= 4;
template <class T> requires small<T> constexpr int pick(T) { return 1; }
template <class T> constexpr int pick(T) { return 2; }
template <class T> struct id { using type = T; };
template <class T> using id_t = typename id<T>::type;
template <class T, class U = typename id<T>::type> struct box { U p; };
template <class T, typename id<T>::type N> struct typed { static constexpr T v = N; };
} // namespace n
int use() {
  n::box<int> b{};
  n::id_t<long> q = 0;
  n::typed<int, 3> t;
  return n::pick(1) + n::pick(2) + n::pick(3.0) + t.v + b.p + int(q);
}
template <class T> struct outer {
  n::box<T> m;
  using P = n::id_t<T>;
  n::typed<T, 1> k;
  static constexpr int r = n::pick(T());
};
template <class T> int body() {
  n::box<T> m{};
  n::id_t<T> p = 0;
  return n::pick(T()) + m.p + p + n::typed<T, 2>::v;
}
outer<char> o;
int z = body<short>() + outer<char>::r;
