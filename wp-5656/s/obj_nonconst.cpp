#include <typeinfo>
struct P { virtual ~P(){} }; struct Q : P {};
template<class T> P vo = Q{};
template<class T> struct A { static P o; static P &r; static const P co; static inline P io{}; static inline P &ir = *new Q; };
template<class T> P A<T>::o; template<class T> P &A<T>::r = *new Q; template<class T> const P A<T>::co{};
int main(){ return 0
#ifdef X
 + (typeid(X) == typeid(Y) ? 0 : 1)
#endif
; }
