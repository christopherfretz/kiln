// the template's own class K, object of a member class
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
template <class T> struct A { struct K { int m() { return 1; } }; struct M : K {}; int f(M &x) { return x.K::m(); } };
int u(A<D> &d, A<D>::M &m) { return d.f(m); }
