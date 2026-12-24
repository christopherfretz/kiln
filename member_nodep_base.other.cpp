// object of a member class without a dependent base, explicitly specialized for E; the class has another entity by the name
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
template <class T> struct A { struct M : ::legacy::B {}; int f(M &x) { return x.legacy::B::m(); } };
template <> struct A<E>::M : E {};
int v(A<E> &d, A<E>::M &m) { return d.f(m); }
