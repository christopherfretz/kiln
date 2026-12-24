// The silent form, no dependent name: a namespace `eh` exists too and is taken, because
// the object's class D<int> is not completed before the lookup. 2 is right.
namespace eh { struct B { int m() { return 1; } }; }
struct O { int m() { return 2; } };
struct Inner { using B = O; };
template <class T> struct D : eh::B, O { using eh = Inner; };
extern D<int> *p;
int g() { return p->eh::B::m(); }
D<int> d, *p = &d;
int main() { return g(); }
