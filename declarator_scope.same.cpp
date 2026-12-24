// trailing return type of an out-of-line member of a member class; the class has the name for the same entity
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
template <class T> struct A { struct M : T { auto f(M *p) -> decltype(p->B::m()); }; };
template <class T> auto A<T>::M::f(M *p) -> decltype(p->B::m()) { return 0; }
int u(A<D>::M &m) { return m.f(&m); }
