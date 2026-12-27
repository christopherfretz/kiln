// [temp.arg.nontype], [temp.variadic]: an argument's value selects the
// specialization. The written pack still determines the expansion length.
// A different key would also give count<true> a second static local (WP-6382).
//@ expect: run
//@ std: c++20
//@ stdout: 2 11 2 2 3
//@ stdout: 6 16 2 2 1 1
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool Q, class X, class Y> using Ct = typename C<Q, X, Y>::type;
struct A { int x; };
struct B { int x; double y; };
#define TR __is_same(V<decltype(T::x)>, void)
template <bool> int sel() { return 2; }
template <> int sel<true>() { return 1; }
struct M { template <bool> static int s() { return 2; } };
template <> int M::s<true>() { return 1; }
template <bool> int count() { static int i; return ++i; }
int sum(int a, int b) { return a + b; }
template <class... T> void select() {
  int a[] = {sel<TR>()...};
  (count<TR>(), ...);
  printf("%d %d %d %d %d\n", (0 + ... + sel<TR>()), 10 * a[0] + a[1],
         sum(sel<TR>()...), (0 + ... + M::s<TR>()), count<true>());
}
template <bool Q> Ct<Q, long, char> rt() { return 3; }
template <bool Q> int nx() noexcept(Q);
template <bool Q> constexpr bool tid() { return Q; }
template <class... T> int f(typename C<tid<TR>(), long, char>::type...) { return sizeof...(T); }
template <class... T> int g(typename C<noexcept(nx<TR>()), long, char>::type...) { return sizeof...(T); }
template <class...> struct L {};
template <class... T> using X = L<typename C<noexcept(nx<TR>()), long, char>::type...>;
template <class... T> using Y = L<typename C<tid<TR>(), long, char>::type...>;
template <class... T> void types() {
  printf("%d %d %d %d %d %d\n", (0 + ... + (int)rt<TR>()), (0 + ... + (int)sizeof(rt<TR>())),
         f<T...>(1, 2), g<T...>(1, 2), (int)__is_same(X<T...>, L<long, long>),
         (int)__is_same(Y<T...>, L<long, long>));
}
int main() { select<A, B>(); types<A, B>(); }
