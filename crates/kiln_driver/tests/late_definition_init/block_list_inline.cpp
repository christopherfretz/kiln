namespace N { constexpr int f(int); struct P{int a,b;}; struct A{int x[2];};
inline int v0=f(0);
inline double v1=f(0);
inline P v2={f(0),1};
inline P v4{f(0),1};
inline int v5{f(0)};
inline bool v6=f(0)==55;
inline A v7={{f(0),1}};
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int use(){ return (int)N::v0+(int)N::v1+N::v2.a+N::v4.a+(int)N::v5+(int)N::v6+N::v7.x[0]; }
int main(){ return use()&127; }
