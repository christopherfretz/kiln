export module ttarg_mod;
export namespace tg {
struct A { template <class> struct Z { int m; }; };
struct B { template <class> struct Z { long m; }; };
template <template <class> class Tm> struct Def { Tm<int> z; };
template <class T> struct W { Def<T::template Z> d; };
template <class P> struct TT { template <class T, template <class> class Tm = T::template Z> struct I { Tm<int> z; }; };
template <class T, template <class> class Tm = T::template Z> using TA = Tm<int>;
template <class T, template <class> class Tm = T::template Z> concept CC = sizeof(Tm<int>) > 0;
template <class P> int lf() { auto g = []<class T, template <class> class Tm = T::template Z>(T) { return 1; }; return g(P{}); }
inline int in_unit() { return sizeof(W<A>) + sizeof(TT<int>::I<A>) + sizeof(TA<A>) + CC<A> + lf<A>(); }
} // namespace tg
