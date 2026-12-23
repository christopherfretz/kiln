extern "C" int printf(const char *, ...);
struct Base { int m() { return 1; } }; using AL = Base; struct OB { int m() { return 2; } };
struct Rd { using AL = OB; }; struct Val : Base, OB, Rd {};
template<class T> struct C; template<class T> struct C<T*> : T { int f() { return this->AL::m(); } };
template<class T> struct O { template<class U> struct N : T { int f() { return this->AL::m(); } }; };
template<class T> struct F : T { friend int fr(F* c) { return c->AL::m(); } };
template<class T> struct Q { struct K : Base {}; int g(K* k) { return k->AL::m(); } };
template<> struct Q<int>::K : Base, OB, Rd {};
template<class T> struct P : T { int f() { return this->AL::m(); } };
int main() { F<Val> fv; Q<int>::K k; printf("%d %d %d %d | %d\n", C<Val*>().f(), O<Val>::N<int>().f(), fr(&fv), Q<int>().g(&k), P<Val>().f()); }
