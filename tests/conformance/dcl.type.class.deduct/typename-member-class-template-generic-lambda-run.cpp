// [dcl.type.class.deduct]/2, [temp.variadic]/5: `typename M<O>::G(t...)` in
// a generic lambda, by itself, in a capture and in a fold over a pack.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 crashes on each function
struct Y { int v = 1; };
struct Z { int v = 2; };
template <class O> struct M {
  template <class T> struct G {
    T t;
    O o;
    G(T a, O b) : t(a), o(b) {}
  };
  template <class T> using A = G<T>;
};
template <class X> constexpr int seven = 0;
template <> constexpr int seven<M<Y>::G<Z>> = 7;
template <class O, class T> int capture() {
  return [](auto... t) { return [y = typename M<O>::G(t..., O{})] { return seven<__remove_cv(decltype(y))>; }(); }(T{});
}
template <class O, class T> int fold() {
  return [](auto... t) { return (seven<decltype(typename M<O>::G(t, O{}))> + ...); }(T{}, T{});
}
template <class O, class T> int alias_capture() {
  return [](auto... t) { return [y = typename M<O>::A(t..., O{})] { return seven<__remove_cv(decltype(y))>; }(); }(T{});
}
template <class O, class T> int alias_fold() {
  return [](auto... t) { return (seven<decltype(typename M<O>::A(t, O{}))> + ...); }(T{}, T{});
}
template <class O, class T> int plain() {
  return [](auto t, auto o) { auto x = typename M<decltype(o)>::G(t, o); return seven<decltype(x)>; }(T{}, O{});
}
int main() {
  if (plain<Y, Z>() != 7) return 5;
  if (capture<Y, Z>() != 7) return 1;
  if (fold<Y, Z>() != 14) return 2;
  if (alias_capture<Y, Z>() != 7) return 3;
  if (alias_fold<Y, Z>() != 14) return 4;
}
