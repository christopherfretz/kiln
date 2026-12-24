// destructor name x.Q::B::~B(), Q is a base of the class
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
struct Q { using B = ::legacy::B; }; struct DS : ::legacy::B, Q {}; 
template <class T> void f(T &x) { x.Q::B::~B(); }
void u(DS &d) { f(d); }
