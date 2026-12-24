// object of type T whose class has a using enum; the class has the name for the same entity
namespace legacy { struct B { int m() { return 1; } int ov(...) { return 1; } int ov(int) { return 1; } template <class U> int f() { return 1; } }; }
struct D : legacy::B {};
struct H { struct legacy { struct B { int m() { return 2; } template <class U> int f() { return 2; } }; }; };
struct E : ::legacy::B, H, H::legacy::B {};
using legacy::B;
template <class T> struct P { T *operator->() { return 0; } };
enum class En { e }; struct DE : D { using enum En; }; template <class T> int f(T &x) { return x.B::m(); }
int u(DE &d) { return f(d); }
