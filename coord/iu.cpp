#include <cstdio>
inline int n=0; inline int next(){return ++n;}
template<int I> struct N { static inline int m = next(); };
template<int I> inline int* vt = &N<I>::m;
int w(int* x = vt<1>);
#ifdef SWAP
inline int f(){ return N<2>::m; }
inline auto h(){ return vt<1>; }
#else
inline auto h(){ return vt<1>; }
inline int f(){ return N<2>::m; }
#endif
int main(){ std::printf("N1=%d N2=%d\n", N<1>::m, N<2>::m); }
