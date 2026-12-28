namespace N { constexpr int f(int); int v=f(0); int r=v; static int e=sizeof(v); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
namespace N { int late=v; }
int main(){ return N::r; }
