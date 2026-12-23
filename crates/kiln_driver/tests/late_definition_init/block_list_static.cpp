namespace N { constexpr int f(int); struct P{int a,b;}; struct A{int x[2];};
static int v0=f(0);
static double v1=f(0);
static P v2={f(0),1};
static P v4{f(0),1};
static int v5{f(0)};
static bool v6=f(0)==55;
static A v7={{f(0),1}};
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int use(){ return (int)N::v0+(int)N::v1+N::v2.a+N::v4.a+(int)N::v5+(int)N::v6+N::v7.x[0]; }
int main(){ return use()&127; }
