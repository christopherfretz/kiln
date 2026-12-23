constexpr int f(int);
int g(){ thread_local int v=f(0); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
