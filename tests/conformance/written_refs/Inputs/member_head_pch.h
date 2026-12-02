namespace mh {
struct A { struct X { int m; }; template <class> struct Z { int m; }; };
struct B { struct X { int m; }; template <class> struct Z { int m; }; };
template <class P> struct M {
  template <class T, typename T::X *Q = nullptr> static int g(T) { return 0; }
  template <class T, class U = typename T::X> struct I { U u; };
  template <class T, typename T::template Z<int> *Q = nullptr> static constexpr int v = 1;
  template <class T, template <class> class Tm = T::template Z> struct J { Tm<int> z; };
};
template <class T, class U> concept C = sizeof(U) > 0;
template <class T> int pf() { C<typename T::X> auto v = 0; return v; }
template <class T, template <class> class Tm = T::template Z> using TA = Tm<int>;
template <class T, template <class> class Tm = T::template Z> concept CC = sizeof(Tm<int>) > 0;
template <class P> int lf() { auto g = []<class T, class = typename T::X>(T) { return 1; }; return g(P{}); }
inline int in_prefix() { return M<int>::g(A{}) + M<int>::I<A>{}.u.m + M<int>::v<A> + pf<A>() + M<int>::J<A>{}.z.m + TA<A>{}.m + CC<A> + lf<A>(); }
} // namespace mh
