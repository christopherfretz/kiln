export module ttarg_mod;
export namespace tg {
struct A { template <class> struct Z { int m; }; };
struct B { template <class> struct Z { long m; }; };
template <template <class> class Tm> struct Def { Tm<int> z; };
template <class T> struct W { Def<T::template Z> d; };
template <class P> struct TT { template <class T, template <class> class Tm = T::template Z> struct I { Tm<int> z; }; };
inline int in_unit() { return sizeof(W<A>) + sizeof(TT<int>::I<A>); }
} // namespace tg
