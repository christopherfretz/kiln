
constexpr int f(int);
inline int au(){ const int v=f(0); return __builtin_constant_p(v)?30:55; }
inline int st(){ static const int v=f(0); return __builtin_constant_p(v)?30:55; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
extern "C" int printf(const char*,...);
int main(){ printf("auto %d static %d\n",au(),st()); }
