#include <typeinfo>
struct P { virtual ~P(){} int m; }; struct Q : P {};
template<class T> P vo = Q{};
template<class T> P &vr = *new Q;
template<class T> struct A { static P o; static P &r; static inline P io{}; static inline P &ir = *new Q; };
template<class T> P A<T>::o; template<class T> P &A<T>::r = *new Q; 
const std::type_info &f(){ return typeid(X); }
