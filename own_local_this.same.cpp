// the template's own X, this-> in a local class; the class has the name for the same entity
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
struct DX : ::legacy::B { using X = ::legacy::B; }; struct EX : ::legacy::B, H, H::legacy::B { using X = H::legacy::B; };
template <class T> struct A { using X = ::legacy::B; int f() { struct L : T { int g() { return this->X::m(); } } l; return l.g(); } };
int u(A<DX> &a) { return a.f(); }
