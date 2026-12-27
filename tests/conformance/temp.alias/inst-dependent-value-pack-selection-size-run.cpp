// [temp.variadic], [temp.spec.partial] (WP-6382): a sizeof argument
// over a pack selects the same function as the literal true. At level
// 22 the call of sel<SIZE> still loses the pack (WP-6028).
//@ expect: run
//@ std: c++20
//@ requires: clang<22
//@ stdout: 2 1 2 2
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
template <bool Q> int nx() noexcept(Q);
template <bool Q> constexpr bool tid() { return Q; }
template <class...> struct L {};
template <bool Q> struct Sb { static int s() { return Q; } };
template <class, class> struct S { static constexpr int n = 0; };
template <class... T> struct S<L<T...>, L<typename C<noexcept(nx<TR>()), T, char>::type...>> {
  static constexpr int n = 1;
};
#define SIZE (sizeof(V<decltype(T::x)> *) == sizeof(void *))
template <class... T> int by_size(typename C<tid<SIZE>(), long, char>::type...) { return sizeof...(T); }
template <class... T> void more() {
  printf("%d %d %d %d\n", (0 + ... + Sb<noexcept(nx<TR>())>::s()), S<L<T...>, L<T...>>::n,
         (0 + ... + sel<SIZE>()), by_size<T...>(1, 2));
}
int main() { more<A, B>(); }
