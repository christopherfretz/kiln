// [temp.variadic] (WP-6382): a probe can find the pack in a default
// argument or a default member initializer. The completed local class
// belongs to the element. Inside a lambda, a fold can consume a pack
// mentioned by an array bound or a choose expression.
//@ expect: run
//@ std: c++20
//@ requires: clang<22
//@ stdout: 12 12 18 18
extern "C" int printf(const char *, ...);
template <class...> using V = void;
struct A { int x; };
struct B { long x; };
#define TRAIT __is_same(V<decltype(T::x)>, void)
#define SIZE (sizeof(V<decltype(T::x)> *) == sizeof(void *))
template <bool X> constexpr bool yes() { return X; }
template <class... T> int argument() {
  return ([] {
    struct L { int f(int n = yes<SIZE>() ? 6 : 7) { return n; } };
    return L().f();
  }() + ...);
}
template <class... T> int field() {
  return ([] {
    struct L { int n = yes<SIZE>() ? 6 : 7; };
    L l;
    return l.n;
  }() + ...);
}
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool Q, class X, class Y> using Ct = typename C<Q, X, Y>::type;
template <class X> struct H { static constexpr int n = sizeof(X) + 1; };
template <class... T> int bound() {
  return [] { return (H<Ct<sizeof(char[TRAIT + 1]) == 2, long, char>>::n + ...); }();
}
template <class... T> int choose() {
  return [] { return (H<Ct<__builtin_choose_expr(TRAIT, true, false), long, char>>::n + ...); }();
}
int main() {
  printf("%d %d %d %d\n", argument<A, B>(), field<A, B>(), bound<A, B>(), choose<A, B>());
}
