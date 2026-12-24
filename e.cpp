// Control for b.cpp: D<int> is complete before the access. 2 is right.
namespace eh { struct B { int m() { return 1; } }; }
struct O { int m() { return 2; } };
struct Inner { using B = O; };
template <class T> struct D : eh::B, O { using eh = Inner; };
D<int> d, *p = &d;
int g() { return p->eh::B::m(); }
int main() { return g(); }
