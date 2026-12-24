// object of a member class that is defined later; the class has another entity by the name
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
template <class T> struct A { struct M; int f(M &x) { return x.legacy::B::m(); } };
template <class T> struct A<T>::M : T {};
int v(A<E> &d, A<E>::M &m) { return d.f(m); }
