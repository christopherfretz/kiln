// [temp.alias]/2, [temp.type]/1: an argument such as
// `sizeof(V<decltype(T::x)> *) != 0` is not value-dependent, so the
// template-id names the specialization its value names; the expression is
// checked again when the enclosing template is instantiated
// ([temp.deduct.general]/8). A use with the value must not get a type made
// from the expression, in either order (WP-5845).
//@ expect: run
//@ std: c++17
//@ stdout: 88 88 8 81 81 10 10 11 22 22
extern "C" int printf(const char *, ...);
template <class...> using V = void;
template <class U, class...> using F = U;
template <class X, class Y> constexpr bool same = false;
template <class X> constexpr bool same<X, X> = true;
struct A { int x; };
struct N {};

// The use in the template comes first.
template <bool, class T> struct E {};
template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
template <class T, class U = Et<sizeof(V<decltype(T::x)> *) != 0, long>> struct Unused;
struct S { Et<true, long> m; };
template <class T, class U = Et<sizeof(V<decltype(T::x)> *) != 0, long>> struct D { U u; };

// The use of the value comes first.
template <bool, class T> struct G {};
template <class T> struct G<true, T> { using type = T; };
template <bool B, class T> using Gt = typename G<B, T>::type;
struct S2 { Gt<true, long> m; };
template <class T, class U = Gt<sizeof(V<decltype(T::x)> *) != 0, long>> struct D2 { U u; };

// Two written forms, one after the other.
template <class T, class U = Et<alignof(F<int, decltype(T::x)>) == 4, long>> struct D3 { U u; };

// The substitution still fails for a class without `x`.
template <class T> Et<sizeof(V<decltype(T::x)> *) != 0, long> f(int);
template <class T> char f(...);
template <class T> Gt<sizeof(V<decltype(T::x)> *) != 0, long> g(int);
template <class T> char g(...);
template <class T, class = long> struct H { static constexpr int v = 0; };
template <class T>
struct H<T, Et<sizeof(V<decltype(T::x)> *) != 0, long>> { static constexpr int v = 1; };
template <class T, class = long> struct H2 { static constexpr int v = 0; };
template <class T>
struct H2<T, Gt<sizeof(V<decltype(T::x)> *) != 0, long>> { static constexpr int v = 1; };

// In a template body, and as an overloaded function's argument.
template <class T> struct B {
  using type = Et<sizeof(V<decltype(T::x)> *) != 0, long>;
  static constexpr bool v = same<type, long>;
};
int ov(long) { return 1; }
int ov(...) { return 2; }
template <class T> int body() { Et<sizeof(V<decltype(T::x)> *) != 0, long> v = 1; return ov(v); }

// Another argument is dependent: the template-ids with the value are the
// same type as before the use in `Unused2`.
template <class T, class U = Et<sizeof(V<decltype(T::x)> *) != 0, T *>> struct Unused2;
template <class T> Et<true, T *> r(T);
template <class T> typename E<true, T *>::type r(T) { return 0; }
template <class T> struct M {
  Et<true, T *> g();
  static constexpr int v = same<Et<true, T *>, typename E<true, T *>::type> ? 2 : 1;
};
template <class T> typename E<true, T *>::type M<T>::g() { return 0; }

int main() {
  int i = 0;
  printf("%d%d ", (int)sizeof(S), (int)sizeof(D<A>));
  printf("%d%d ", (int)sizeof(S2), (int)sizeof(D2<A>));
  printf("%d ", (int)sizeof(D3<A>));
  printf("%d%d ", (int)sizeof(f<A>(0)), (int)sizeof(f<N>(0)));
  printf("%d%d ", (int)sizeof(g<A>(0)), (int)sizeof(g<N>(0)));
  printf("%d%d ", H<A>::v, H<N>::v);
  printf("%d%d ", H2<A>::v, H2<N>::v);
  printf("%d%d ", (int)B<A>::v, body<A>());
  M<int> m;
  printf("%d%d ", M<int>::v, r(i) == 0 && m.g() == 0 ? 2 : 1);
  printf("%d%d\n", same<Et<true, long>, long> ? 2 : 1, same<Gt<true, long>, long> ? 2 : 1);
}
