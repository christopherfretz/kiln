#define CE __builtin_is_constant_evaluated()
constexpr int f(int);
extern int bad;
int plain(){ const int v= CE ? bad : 9; return v; }
int late(){ const int v= CE ? bad : f(0); return v; }
inline int dlate(){ const int v= CE ? bad : f(0); return v; }
inline int dpure(){ const int v= f(0); return v; }
template<class T> int tlate(){ const int v= CE ? bad : f(0); return v; }
int early=sizeof(tlate<int>());
enum E { a, b=3 };
int rej(){ const E v=(E)100; return v; }
int flt(){ const int v=(int)(__builtin_inf()*0 > 1) + (1.0/0.0 > 1); return v; }
int flt2(){ const bool v=(1.0/0.0) > 1; return v; }
int shl(){ const int v=1<<40; return v; }
int neg(){ const int v=(-1)<<2; return v; }
int leak(){ const bool v = new int(3) != nullptr; return v; }
int ref(){ const int &r = CE ? bad : f(0); return r; }
constexpr int f(int){ return CE?30:55; }
int use(){ return dlate()+dpure()+tlate<int>()+tlate<long>(); }
