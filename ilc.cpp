#include <initializer_list>
template<class U> struct C { int a; C(int x) : a(x) {} C(const C &o) : a(o.a) {} ~C() { a = 0; } };
int ilc(std::initializer_list<C<int>> l) { return (int)l.size(); }
int g = 1;
template<class T> int go() { return ilc({g, g}); }
int main() { return go<int>() - 2; }
