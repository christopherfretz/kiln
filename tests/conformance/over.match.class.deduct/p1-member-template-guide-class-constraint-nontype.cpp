// [over.match.class.deduct]/1: as
// p1-member-template-guide-class-constraint-run.cpp, with a constant and a
// template template parameter on both levels.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): clang 19 and 22 cannot deduce a constant or template template parameter of a member class template ("couldn't infer template argument 'T'"), constrained or not
template <int> struct I {};
template <class> struct S1 { static constexpr int n = 1; };
template <class> struct S2 { static constexpr int n = 2; };
template <int O> struct N {
  template <int T> requires(O < T) struct G { G(I<T>) {} };
};
template <template <class> class O> struct TT {
  template <template <class> class T> requires(O<int>::n < T<int>::n) struct G { G(T<char>) {} };
};
template <class A> concept N1 = requires(A a) { N<1>::G(a); };
template <class A> concept N3 = requires(A a) { N<3>::G(a); };
template <class A> concept T1 = requires(A a) { TT<S1>::G(a); };
template <class A> concept T2 = requires(A a) { TT<S2>::G(a); };
static_assert(N1<I<2>> && !N1<I<0>> && !N3<I<2>> && N3<I<4>>);
static_assert(T1<S2<char>> && !T1<S1<char>> && !T2<S2<char>> && !T2<S1<char>>);
