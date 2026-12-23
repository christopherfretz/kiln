// [over.match.class.deduct]/1: two forms of WP-5697. A constructor's trailing
// requires-clause with two requirements reads both template parameters'
// arguments, also from a concept that deduces; the type-constraint of a
// member class template reads the member's argument, not the enclosing one.
//@ std: c++20
//@ expect: run
struct A { int m() const; using type = int; char c[3]; };
struct B { char c[5]; };
struct N { using type = int; char c[7]; };

template <class T> struct G {
  template <class U> G(T t, U) requires requires { typename T::type; t.m(); } {}
};
template <class T> concept CG = requires(T t) { G(t, 1); };
static_assert(CG<A>);
static_assert(!CG<B>); // the first requirement fails
static_assert(!CG<N>); // the second one

// Each requirement on another parameter: one satisfied, one not.
template <class T> struct H {
  int n;
  template <class U> H(T t, U u)
    requires requires { typename T::type; requires sizeof(u) == 5; }
      : n(sizeof(t) * 10 + sizeof(u)) {}
};
template <class T, class U> auto h(int) -> decltype(H(T{}, U{}), 1) { return H(T{}, U{}).n; }
template <class T, class U> int h(long) { return 0; }

template <class T> concept C1 = true;
template <class O> struct M {
  template <C1 T> struct G { G(T, int); };
};
template <class T> concept Three = sizeof(T) == 3;
template <class T, class O> concept Smaller = sizeof(T) < sizeof(O);
template <class O> struct K {
  template <Three T> struct G { int n; G(T, O) : n(sizeof(T) * 10 + sizeof(O)) {} };
  template <Smaller<O> T> struct S { int n; S(T, O) : n(sizeof(T) * 10 + sizeof(O)) {} };
};
template <class T, class O> auto g(int) -> decltype(typename K<O>::G(T{}, O{}), 1) { return typename K<O>::G(T{}, O{}).n; }
template <class T, class O> int g(long) { return 0; }
template <class T, class O> auto s(int) -> decltype(typename K<O>::S(T{}, O{}), 1) { return typename K<O>::S(T{}, O{}).n; }
template <class T, class O> int s(long) { return 0; }

using Deduced = decltype(M<int>::G{1, 2});
template <class T, class U> constexpr bool same = false;
template <class T> constexpr bool same<T, T> = true;
static_assert(same<Deduced, M<int>::G<int>>);

int main() {
  if (h<A, B>(0) != 35 || h<B, A>(0) != 0 || h<B, B>(0) != 0 || h<A, A>(0) != 0) return 1;
  K<B>::G a{A(), B()};
  if (a.n != 35) return 2;
  if (g<A, B>(0) != 35 || g<B, A>(0) != 0 || g<A, A>(0) != 33 || g<B, B>(0) != 0) return 3;
  if (s<A, B>(0) != 35 || s<B, A>(0) != 0 || s<N, B>(0) != 0 || s<B, N>(0) != 57) return 4;
  return 0;
}
