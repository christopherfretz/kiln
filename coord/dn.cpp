#include <cstdio>
int n=0; int next(){return ++n;}
template<int N> int vt = next();
int a = next();
int w(int x = vt<1>);
struct S { int k = vt<3>; };
int c = next();
int main(){ std::printf("a=%d c=%d n=%d (vt1, vt3 named only)\n", a, c, n); }
