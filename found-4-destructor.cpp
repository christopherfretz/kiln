#include <new>
struct D1 { int v = 1; ~D1() {} };
template<class T> struct TB { ~TB() {} };
struct W : TB<int> {};
template<class T> struct C : T { static void f(C& x) { x.TB<int>::~TB(); } };
int main() { alignas(C<W>) char b[sizeof(C<W>)]; C<W>* p = new (b) C<W>; C<W>::f(*p); }
