struct Base { int m() { return 1; } }; struct OB { int m() { return 2; } }; using AL = Base;
struct Val : Base, OB { using AL = OB; };
template<class U> struct Ptr { U* p; U* operator->() { return p; } };
template<class T> struct C : T { int f() { Ptr<C> w{this}; return w->AL::m(); } };
int main() { C<Val> x; return x.f(); }
