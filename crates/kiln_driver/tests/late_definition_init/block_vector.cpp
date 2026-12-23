typedef int V __attribute__((vector_size(8)));
namespace N { constexpr int f(int); static V a={f(0),1}; V b={f(0),1}; static _Complex double c={(double)f(0),1.0}; _Complex double d={(double)f(0),1.0}; struct P{int x,y;}; struct Q{ P p; int z[2]; }; static Q q={{f(0),1},{2,f(1)}}; struct R{ int x; constexpr R(int a):x(a){} }; static R r[2]={R(f(0)),R(1)};
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int main(){ return N::a[0]+N::b[0]+N::q.p.x+N::r[0].x==220; }
