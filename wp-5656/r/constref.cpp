#include <typeinfo>
struct P { virtual ~P() {} }; struct Q : P {}; Q q; P p; P &dyn() { return q; }
template<class T> P &c = q; template<class T> P &d = dyn(); template<class T> struct A { static P &c, &d; static constexpr P &k = q; };
template<class T> P &A<T>::c = q; template<class T> P &A<T>::d = dyn();
template<> P &c<char> = p; template<> P &A<char>::c = p;
template<class T> bool twice() { return typeid(c<int>) == typeid(Q) && typeid(d<int>) == typeid(Q) && typeid(d<T>) == typeid(Q); }
int main() { bool ok = typeid(c<int>) == typeid(Q) && typeid(d<int>) == typeid(Q) && typeid(A<int>::c) == typeid(Q) && typeid(A<int>::d) == typeid(Q) && typeid(A<int>::k) == typeid(Q)
 && typeid(c<char>) == typeid(P) && typeid(A<char>::c) == typeid(P) && twice<int>() && twice<long>(); return ok ? 0 : 1; }
