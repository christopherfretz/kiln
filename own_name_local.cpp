// the template's own local class K, object of a local class
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
template <class T> int f() { struct K { int m() { return 1; } }; struct M : K, T {} x; return x.K::m(); }
int u() { return f<D>(); }
