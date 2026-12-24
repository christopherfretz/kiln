// destructor name x.K::B::~B() with the template's own K; the class lacks K
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
struct DX : ::legacy::B { using X = ::legacy::B; }; struct EX : ::legacy::B, H, H::legacy::B { using X = H::legacy::B; };
template <class T> struct A { struct K { using B = ::legacy::B; }; void f(T &x) { x.K::B::~B(); } };
void u(A<EX> &a, EX &d) { a.f(d); }
