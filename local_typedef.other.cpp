// local class with a base that declares B as legacy::B; the class has another entity by the name
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
template <class T> int f() { struct Z : T { using B = ::legacy::B; }; struct L : Z {} x; return x.legacy::B::m(); }
int v() { return f<E>(); }
