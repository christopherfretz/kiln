// [temp.variadic]/8, [stmt.if]/2: the pack is named only in the
// discarded branch of an if constexpr in a lambda-expression.
//@ expect: run
template <class T> concept No = sizeof(T) == 99;
template <class T> concept Yes = true;
struct X {};
struct Y { using type = int; };
struct Z {};
template <bool B> struct Q { static constexpr bool v = B; };
template <class... T> constexpr bool all(T... t) { return (t && ...); }
template <class... T> constexpr int sum(T... t) { return (0 + ... + t); }
template <class T, class... Ts> constexpr bool f() {
  return all([] { if constexpr (No<T>) return sizeof(Ts) == 0; else return true; }()...);
}
template <class T, class... Ts> constexpr int nested() {
  return sum([] { return [] { if constexpr (No<T>) return int(sizeof(Ts)); else return 5; }(); }()...);
}
template <class T, class... Ts> constexpr int fold() {
  return (0 + ... + [](int i) { if constexpr (!No<T>) return i; else return Ts(); }(3));
}
template <class T, class... Ts> constexpr int arms() {
  return sum((false && sizeof(Ts) ? 1 : 2)...) + sum((No<T> ? int(sizeof(Ts)) : 7)...);
}
template <class T, class... Ts> constexpr int req() {
  return sum([] { if constexpr (requires { requires No<T>; typename Ts::nope; }) return 100; else return 1; }()...);
}
template <class T> constexpr int params(auto... p) {
  return sum([&] { if constexpr (No<T>) return p; else return 4; }()...);
}
int main() {
  if (!f<X, Z, Z>() || !f<X>()) return 1;
  if (nested<X, Z, Z>() != 10 || nested<X>() != 0) return 2;
  if (fold<X, Z, Z, Z>() != 9 || fold<X>() != 0) return 3;
  if (arms<X, Z, Z>() != 18) return 4;
  if (req<X, Z, Z>() != 2 || req<X>() != 0) return 5;
  if (params<X>(1, 2) != 8 || params<X>() != 0) return 6;
}
