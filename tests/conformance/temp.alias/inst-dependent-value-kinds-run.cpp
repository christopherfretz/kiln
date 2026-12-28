// [temp.type]/1, [temp.arg.nontype]: the value of an instantiation-dependent
// alias argument of every kind: class type, enumeration, pointer, `auto`, a
// pack element and a default argument; and such an alias as an argument of
// another alias and of a template template parameter; and a type argument that
// holds such a value, whose substitution can still fail (WP-5845).
//@ expect: run
//@ std: c++20
//@ stdout: 4 4 5 4 6 5 8 3 1 8 14 14 21
extern "C" int printf(const char *, ...);
template <class...> using V = void; template <class U, class...> using F = U;
struct A { int x; }; struct Lit { int a; }; enum class En { p, q }; int gl;
template <Lit L> struct W1 { char c[L.a]; }; template <Lit L> using A1 = W1<L>;
template <En e> struct W2 { char c[(int)e + 3]; }; template <En e> using A2 = W2<e>;
template <int *p> struct W3 { static constexpr int v = p == &gl ? 5 : 6; }; template <int *p> using A3 = W3<p>;
template <auto a> struct W4 { char c[a]; }; template <auto a> using A4 = W4<a>;
template <int... I> struct W5 { char c[(I + ...)]; }; template <int... I> using A5 = W5<I...>;
template <class T, int I = sizeof(F<int, decltype(T::x)>)> using A6 = W5<I, 1>;
template <class T> struct S {
  A1<Lit{(int)sizeof(F<int, decltype(T::x)>)}> a; A2<(En)(sizeof(F<int, decltype(T::x)>) == 4)> b; A3<(F<int *, decltype(T::x)>)&gl> c;
  A4<sizeof(F<int, decltype(T::x)>)> d; A5<sizeof(F<int, decltype(T::x)>), 2> e; A6<T> f; };
template <bool, class T> struct E {}; template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
template <template <bool, class> class TT, class T> struct Ap { using type = TT<sizeof(V<decltype(T::x)> *) != 0, long>; };
template <class T> using N1 = Et<sizeof(Et<sizeof(V<decltype(T::x)> *) != 0, long>) == 8, Et<sizeof(V<decltype(T::x)> *) != 0, char[3]>>;
template <class T> using Id = T; template <class, class T> using If = T; struct N {};
template <class T> struct S7 { Id<W4<sizeof(V<decltype(T::x)> *)>> a; };
template <class T, class = If<W4<sizeof(V<decltype(T::x)> *)>, long>> char f7(int); template <class T> int f7(...);
template <class T> If<W4<sizeof(V<decltype(T::x)> *)>, char> r7(int); template <class T> int r7(...);
template <class T, class = void> struct P7 { static constexpr int v = 1; };
template <class T> struct P7<T, If<W4<sizeof(V<decltype(T::x)> *)>, void>> { static constexpr int v = 2; };
int main() {
  S<A> s;
  printf("%d %d %d %d %d %d ", (int)sizeof(s.a), (int)sizeof(s.b), decltype(s.c)::v,
         (int)sizeof(s.d), (int)sizeof(s.e), (int)sizeof(s.f));
  printf("%d %d %d ", (int)sizeof(typename Ap<Et, A>::type), (int)sizeof(N1<A>),
         sizeof(Et<true, char[3]>) == 3);
  printf("%d %d%d %d%d %d%d\n", (int)sizeof(S7<A>::a), (int)sizeof(f7<A>(0)), (int)sizeof(f7<N>(0)),
         (int)sizeof(r7<A>(0)), (int)sizeof(r7<N>(0)), P7<A>::v, P7<N>::v);
}
