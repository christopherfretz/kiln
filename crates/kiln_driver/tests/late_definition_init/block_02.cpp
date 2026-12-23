namespace N { constexpr int f(int); int v=f(0); }
namespace N { constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int main(){ return N::v; }
