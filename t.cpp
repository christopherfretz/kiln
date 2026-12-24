// template with a dependent object: compilers differ.
namespace legacy { struct B { int m() { return 1; } }; }
struct OB { int m() { return 2; } };
struct Has : legacy::B, OB { struct legacy { using B = OB; }; };
template <class T> struct P { T* p; T* operator->() { return p; } };
template <class T> int f(P<T> p) { return p->legacy::B::m(); }
int main() { Has h; return f(P<Has>{&h}); }
