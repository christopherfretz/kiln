// [temp.variadic]/5, /8: every place of a pattern in which an alias argument
// over a type trait of the pack can be the only trace of the pack. `Arg` is
// `long` for each element, 8 bytes; `char` would be 1 byte (WP-6382).
//   S                           a pack of bases, its mem-initializers, and
//                               members named through the implicit `this`
//   pointer, row                a pointer to member; a static array whose bound
//                               only its definition has
//   Match, Derived              a partial specialization, and its bases
//   Using                       a using-declaration that is a pack expansion
//   list, count                 a template argument list, counted by `sizeof...`
//   Aligned                     an alignment-specifier
//   capture                     an init-capture pack
//   throws                      an exception specification
// ARG is another argument in inst-dependent-value-pack-places-call-run.cpp.
//@ expect: run
//@ std: c++20
//@ stdout: 8 8 8 9 9 18 64 21 17 9
//@ stdout: 24 28 8 16 1 0
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
struct B { int x; double y; };
struct N {};
#define TRAIT __is_same(V<decltype(T::x)>, void)
#ifndef ARG
#define ARG TRAIT
#endif
#define Arg Ct<(ARG), long, char>
template <class T> struct Hold {
  T value = 1;
  constexpr Hold(int i = 1) : value(i) {}
  int size() { return sizeof(T) + 1; }
  static int row[];
};
template <class T> int Hold<T>::row[sizeof(T)];
template <class T> int bytes(T) { return sizeof(T); }
template <class... T> struct S : Hold<Arg>... {
  S() : Hold<Arg>(3)... {}
  int member() { return (bytes(Hold<Arg>::value) + ...); }
  int access() { return (Hold<Arg>::size() + ...); }
  int this_() { return (this->Hold<Arg>::size() + ...); }
};
template <class... T> int pointer() { Hold<long> h; return ((h.*(&Hold<Arg>::size))() + ...); }
template <class... T> int row() { return (int(sizeof(Hold<Arg>::row)) + ...); }
template <class...> struct L { static constexpr int bytes = 0; };
template <class X, class... Y> struct L<X, Y...> { static constexpr int bytes = sizeof(X) + 2 * L<Y...>::bytes; };
template <class, class> struct Match { static constexpr int value = 1; };
template <class... T> struct Match<L<T...>, L<Arg...>> { static constexpr int value = 2; };
template <class> struct Derived;
template <class... T> struct Derived<L<T...>> : Hold<Arg>... {
  int get() { return (Hold<Arg>::size() + ...) + sizeof(Derived); }
};
template <class... T> struct Using : Hold<Arg>... { using Hold<Arg>::size...; };
template <class... T> int list() { return L<Arg...>::bytes; }
template <class... X> constexpr int number() { return 10 * sizeof...(X) + (sizeof(X) + ...) / 2; }
template <class... T> int count() { return number<Arg...>(); }
template <class... T> struct Aligned { alignas(Arg...) char c; };
template <class... T> int capture() { return [... v = Arg(1)] { return int((sizeof(v) + ...)); }(); }
template <class... T> void throws() noexcept(((sizeof(Arg) == 8) && ...));
template <class... T> void throws_char() noexcept(((sizeof(Arg) == 1) && ...));
int main() {
  S<A> s;
  printf("%d %d %d %d %d ", int(sizeof(S<A>)), int(sizeof(s.value)), s.member(), s.access(), s.this_());
  printf("%d %d ", pointer<A, B>(), row<A, B>());
  printf("%d %d ", Match<L<A, B>, L<long, long>>::value * 10 + Match<L<A>, L<char>>::value, Derived<L<A>>().get());
  printf("%d\n%d %d ", Using<A>().size(), list<A, B>(), count<A, B>());
  printf("%d %d ", int(alignof(Aligned<A, B>)), capture<A, B>());
  printf("%d %d\n", noexcept(throws<A, B>()), noexcept(throws_char<A, B>()));
}
