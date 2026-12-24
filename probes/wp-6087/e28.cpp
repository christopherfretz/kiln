struct C { C(); C(const C &); C(int); ~C(); int n; };
struct G { int n; };
template <int I> struct Id {};
template <class T> struct B { B(); B(int); };
template <class T> struct Ag { int n; };
int f(C); int f(int, C); int f(B<Id<21>>); int f(G); struct M { int g(C); };
void t(int a, bool k, M m, C c) {
  C v[2] = {C{(C{})}, C{C{}}}; (void)v;
}
