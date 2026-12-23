
constexpr int f(int);
inline int rv(){ const int v=f(0); return v; }
inline int plus(){ const int v=f(0); return +v; }
inline int bcp(){ const int v=f(0); return __builtin_constant_p(v)?30:55; }
template<class T> auto t(){ const int v=f(0); return +v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
extern "C" int printf(const char*,...);
int main(){ printf("%d %d %d %d %d\n",rv(),plus(),bcp(),t<int>(),t<long>()); }
