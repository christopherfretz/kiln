// this->, class without a dependent base, calls that depend on T; the class has the name for the same entity
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
template <class T> struct C : ::legacy::B { int f() { return this->B::ov(T()) + this->B::template f<T>(); } };
int u(C<D> &d) { return d.f(); }
