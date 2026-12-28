// [temp.variadic]/8, [temp.alias]/2: a type trait over an unexpanded pack is
// not evaluated before the expansion: each element gives its own value.
// `__is_same(V<decltype(T::x)>, void)` is `true` for every element, so `Ct`
// names `long`; a value taken from the pattern would name `char`, in the
// parameter types, a base clause, a fold, a capture and a nested pack
// (WP-5845).
//@ expect: run
//@ std: c++20
//@ stdout: 1 11 11 1 2 11 11 11 2 1 9 8 1
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <class U, class...> using F = U;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
struct A2 { int x; };
struct N {};
struct B0 {};
struct B1 : B0 {};
int ov(long) { return 1; }
int ov(char) { return 2; }
template <class...> struct L {};
int all(L<>) { return 0; }
template <class... R> int all(L<long, R...>) { return 1 + 10 * all(L<R...>{}); }
template <class... R> int all(L<char, R...>) { return 2 + 10 * all(L<R...>{}); }

template <class... T> int param(Ct<__is_same(V<decltype(T::x)>, void), long, char>... v) { return (ov(v) + ...); }
template <class... T> int list(L<Ct<__is_void(V<decltype(T::x)>), long, char>...> l) { return all(l); }
template <class... T> int body() { return all(L<Ct<__is_base_of(B0, F<B1, decltype(T::x)>), long, char>...>{}); }
template <class W> struct Hold { W v = 1; };
template <class... T> struct Base : Hold<Ct<__is_same(V<decltype(T::x)>, void), long, char>>... {};
template <class... T> int fold() { return (ov(Ct<__is_convertible(F<int, decltype(T::x)>, long), long, char>(1)) + ...); }
template <class... T> int capture() { return [... v = Ct<__is_same(V<decltype(T::x)>, void), long, char>(1)] { return all(L<__remove_const(decltype(v))...>{}); }(); }
template <class... T> struct O {
  template <class... U> static int nested() { return all(L<Ct<__is_same(V<decltype(T::x)>, void), U, char>...>{}); }
};
template <class T> using Id = T;
template <class... T> int inner() { return all(L<Id<Ct<__is_same(V<decltype(T::x)>, void), long, char>>...>{}); }
template <class... T> int size() { return (ov(Ct<(sizeof(V<decltype(T::x)> *) != 0), long, char>(1)) + ...); }

// The substitution still fails for a class without `x`, and the value the
// pattern might have had names its own type.
template <class... T> int fail(L<Ct<__is_same(V<decltype(T::x)>, void), long, char>...> *) { return 1; }
template <class...> int fail(...) { return 9; }

int main() {
  printf("%d %d %d %d ", param<A>(1), list<A, A2>({}), body<A, A2>(), ov(Base<A>().v));
  printf("%d %d %d ", fold<A, A2>(), capture<A, A2>(), O<A, A2>::nested<long, long>());
  printf("%d %d %d %d ", inner<A, A2>(), size<A, A2>(), fail<A>(nullptr), fail<N>(nullptr));
  printf("%d %d\n", (int)sizeof(Ct<true, long, char>), (int)sizeof(Ct<false, long, char>));
}
