// p->legacy::B::m(): the first name is looked up in the class of the object expression
// (after the overloaded operator-> chain) first. 2 is right; no template needed.
namespace legacy { struct B { int m() { return 1; } }; }
struct OB { int m() { return 2; } };
struct Has : legacy::B, OB { struct legacy { using B = OB; }; };
struct P { Has* p; Has* operator->() { return p; } };
int main() { Has h; P p{&h}; return p->legacy::B::m(); }
