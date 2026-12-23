#include <cstdio>
int n=0; int next(){return ++n;}
template<int N> int vt = next();
int w(int x = vt<1>);
#ifdef SWAP
int h(){ return vt<1>; }
int f(){ return vt<2>; }
#else
int f(){ return vt<2>; }
int h(){ return vt<1>; }
#endif
int main(){ std::printf("vt1=%d vt2=%d vt3=%d\n", vt<1>, vt<2>, 0); }
