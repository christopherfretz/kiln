// [temp.variadic]/5, /8, [temp.arg.explicit]/9: a pack that only the written
// template arguments or the qualifier of a name hold. `Ct<.., A, B>` is `A`
// whatever the element is, so the specialization that is named does not show
// the pack `T`, but the expression contains it and is expanded, also after the
// explicit arguments of a call were substituted (WP-6028, WP-6382).
//   Bounds                   an array bound, without an alias around it
//   fold                     in a fold-expression
//   argument, trait, scope   in the argument of another alias
//   again                    two overloads, each declared twice
//@ expect: run
//@ std: c++20
//@ stdout: 2 2 16 16 16 12
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
struct A { int x; };
struct B { int x; double y; };
char by_type(A);
int by_type(B);
template <class T> T dv();
template <class T> struct Name { static T dv(); };
template <unsigned long N> constexpr unsigned long number() { return N; }
#define SIZE (sizeof(V<decltype(T::x)> *) == 8)
#define TRAIT __is_same(V<decltype(T::x)>, void)
#define NUMBER number<sizeof(V<decltype(T::x)> *)>()
template <class... T> struct Bounds { static int count(char (*...v)[sizeof(by_type(dv<Ct<SIZE, A, B>>()))]) { return sizeof...(v); } };
template <class... T> int fold() { return (int(sizeof(by_type(dv<Ct<SIZE, A, B>>()))) + ...); }
template <class... T> int argument(Ct<sizeof(by_type(dv<Ct<SIZE, A, B>>())) == 1, long, char>... v) { return (int(sizeof(v)) + ...); }
template <class... T> int trait(Ct<sizeof(by_type(dv<Ct<TRAIT, A, B>>())) == 1, long, char>... v) { return (int(sizeof(v)) + ...); }
template <class... T> int scope(Ct<sizeof(by_type(Name<Ct<SIZE, A, B>>::dv())) == 1, long, char>... v) { return (int(sizeof(v)) + ...); }
template <class... T> int again(Ct<NUMBER == 8, long *, char>...);
template <class... T> int again(Ct<NUMBER == 4, long *, char>...);
template <class... T> int again(Ct<NUMBER == 8, long *, char>...) { return 1; }
template <class... T> int again(Ct<NUMBER == 4, long *, char>...) { return 2; }
int main() {
  printf("%d %d ", Bounds<A, B>::count(nullptr, nullptr), fold<A, B>());
  printf("%d %d %d ", argument<A, B>(1, 1), trait<A, B>(1, 1), scope<A, B>(1, 1));
  printf("%d\n", again<A>((long *)0) * 10 + again<A>('a'));
}
