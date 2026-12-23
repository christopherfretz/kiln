#include <typeinfo>
struct P { virtual ~P(){} P(){} P(int); }; struct Q : P {};
P &h(P&a, P&b){ return a; }
int k(int); extern P p;
template<int N> P &g(P&p){ return p; }
template<int N> struct A { static P o; static P &r; static inline P io{k(N)}; static inline P &ir = g<N>(*new Q); };
template<int N> P A<N>::o; template<int N> P &A<N>::r = *new Q;
template<int N> P v = Q{}; template<int N> P &vr = *new Q;
const std::type_info &f(){ return typeid(X); }
